# Economy subsystems: starting numbers, starting levels and herds

Extracted verbatim from [docs/economy-design.md](../economy-design.md) (§3.12–§3.14) to keep the economy design index compact.

### 3.12 The starting numbers (Firm: approved by the owner, 2026-11-08, as placeholders for tuning)

**Units:**
- **hunger and tier values** are in person-days: how many people one unit covers for one day. Each person needs 1 person-day of each
  tier each day, and fulfilment is the share covered;
- **hunger** is derived from about 2,000 kcal per person per day;
- **prices** are in a notional value unit;
- **storage:** hunger and tier values are stored in hundredths of a person-day (r11), and ‰ multipliers in integers.

| Good | Unit | Weight | Volume | Hunger | Necessities | Niceties | Luxuries | Price |
|---|---|---|---|---|---|---|---|---|
| hardwood | load | 50 kg | 100 L | – | – | – | – | 10 |
| peat | load | 50 kg | 150 L | – | – | – | – | 6 |
| oats | bushel | 14.5 kg | 35 L | 18 | 18 | – | – | 100 |
| barley | bushel | 21.8 kg | 35 L | 28 | 28 | – | – | 120 |
| oatmeal (CK-877) | bag | 2.1 kg | 4.2 L | – | – | – | – | 26 |
| barley flour (CK-877) | bag | 3.8 kg | 7.6 L | – | – | – | – | 33 |
| husks (CK-877) | sack | 4 kg | 32 L | – | – | – | – | 1 |
| peas and beans | bushel | 27 kg | 35 L | 46 | 46 | – | – | 120 |
| vegetables | bushel | 20 kg | 35 L | 3 | 3 | 1 | – | 40 |
| apples | bushel | 18 kg | 35 L | 4.7 | 4.7 | 10 | 10 | 150 |
| dairy (butter, cheese) | pound | 0.45 kg | 0.5 L | 1 | 1 | 1 | – | 40 |
| beef | pound (salted) | 0.45 kg | 0.5 L | 0.6 | 0.6 | 0.3 | – | 10 |
| pork | pound (salted) | 0.45 kg | 0.5 L | 0.7 | 0.7 | 0.35 | – | 9 |
| mutton | pound (salted) | 0.45 kg | 0.5 L | 0.6 | 0.6 | 0.1 | – | 8 |
| fish | pound (dried or salted) | 0.45 kg | 1 L | 0.6 | 0.6 | 0.2 | – | 30 |
| seabirds | bird | 1 kg | 3 L | 0.5 | 0.5 | 0.2 | – | 20 |
| ale | gallon | 4.6 kg | 5 L | 1 | – | 4 | – | 60 |
| mead | gallon | 5 kg | 5 L | 1.5 | – | 4 | 4 | 300 |
| wine | gallon | 4.6 kg | 5 L | 1.5 | – | 4 | 8 | 600 |
| honey | pound | 0.45 kg | 0.35 L | 0.7 | – | 2 | 2 | 120 |
| herbs | pound (dried) | 0.45 kg | 2 L | – | – | 10 | 5 | 100 |
| wool | pound (fleece) | 0.45 kg | 3 L | – | – | – | – | 40 |
| beeswax | pound | 0.45 kg | 0.5 L | – | – | 5 | – | 150 |
| tallow (CK-724) | pound | 0.45 kg | 0.5 L | – | – | 1 | – | 30 |
| soap (CK-820) | pound | 0.45 kg | 0.5 L | – | – | 1.3 | – | 40 |
| bone and horn (CK-802) | pound | 0.45 kg | 0.6 L | – | – | – | – | 1 |
| hides | hide (dried) | 10 kg | 30 L | – | – | – | – | 200 |
| sheepskins (CK-802) | skin (dried) | 0.9 kg | 3 L | – | – | – | – | 20 |
| linen | pound of cloth | 0.45 kg | 2 L | – | – | – | – | 275 |
| hemp | pound of fibre | 0.45 kg | 4 L | – | – | – | – | 50 |
| flax (CK-812) | pound of fibre | 0.45 kg | 4 L | – | – | – | – | 30 |
| woollen cloth (CK-812) | pound of cloth | 0.45 kg | 2 L | – | – | – | – | 210 |
| leather (CK-812) | pound of leather | 0.45 kg | 1 L | – | – | – | – | 25 |
| cattle (live) | head | 250 kg | (herd) | – | – | – | – | 2,400 |
| pigs (live) | head | 80 kg | (herd) | – | – | – | – | 600 |
| sheep (live) | head | 35 kg | (herd) | – | – | – | – | 300 |
| horses (live) | head | 400 kg | (herd) | – | – | – | – | 6,000 |

- **Flax and hemp** have a per-person cap of 5 lb each, as have linen, woollen cloth and leather. A full farm of mixed subsistence farming harvests 57 lb of flax and
  3 lb of hemp in September, and a full nunnery farm 300 lb of flax by its nuns. In the choice of land flax counts 9‰ of a farm's score and hemp 1‰. No field gives finished
  cloth (CK-812).
- **Weights and volumes** are standard approximations for research: a Winchester bushel is 35.2 L, and an ale gallon is about 4.6 L.
  Medieval measures varied.
- **Prices are r7's ×10**, so that the meats and the cheap goods have integer prices. The relative values are unchanged.
- **Live animals have no volume,** because they are not stored (§3.14). Their weight and size are for cargo later. Their price is the
  value of the live animal, which is above its meat.
- **Eating** is in proportion to what a pop holds (§3.7). r7's 60-day gate on niceties is withdrawn (r14).
- **Pop stores** hold 720 L per person: about 450 days of a normal diet at about 1.6 L per person-day (§3.15).

**The pop types:**

| Type | Dependent base | Births per worker per year | Deaths per year (workers / dependents) | Expects (N / W / L, %) |
|---|---|---|---|---|
| peasant | 400‰ | 67‰ | 20‰ / 60‰ | 100 / 0 / 0 |
| labourer | 400‰ | 67‰ | 20‰ / 60‰ | 100 / 30 / 0 |
| clergy | 120‰ | see §3.8 for the current birth rule | 25‰ / 75‰ | 100 / 50 / 10 |

- **These rates** are about 40 births and 36 deaths per thousand people a year: about +0.4% a year when well fed at normal crowding,
  and decline under strain.
- **Dependents** die at 3 times the workers' rate, stored as `dependent_deaths_pm_year` (§3.8).
- **The dependent share** drifts back 10‰ of its gap a month, by moving whole people between the counts (§6.1).

**The response curves** (multipliers in ‰, linear between points):

| Curve | Points |
|---|---|
| births by food, N (r17) | 300→0, 500→200, 800→700, 1000→1000 |
| births by crowding, C | 0→1100, 1000→1000, 1500→700, 2000→400 |
| births by satisfaction, S | −100→850, 0→1000, +100→1100 |
| births by literacy | flat 1000 |
| deaths by hunger, N (r17) | ≥800→1000, 500→1200, 300→5000, 0→100000 |
| deaths by comfort, `min(1000, W + L/2)` | 0→1000, 1000→900 |
| deaths by crowding, C (squared for dependents) | 0→900, 1000→1000, 1500→1300, 2000→1800 |

- **Crowding** is each pop's crowding against housing (§3.8; owner-signed 2026-11-09). The old `C = people × 1000 / (usable cells × 8)`
  is withdrawn. With these housing values, place crowding starts at a median of about 1,170‰ (prototype estimate). Most of it falls on
  the unemployed, since the scenario has more peasants than farm jobs.
- **Needs** move 50‰ of the gap towards today's fulfilment each day. A dry store halves necessities in about 2 weeks, and deaths start
  rising around day 10.
- **The satisfaction baseline:**
  - −10 per 100‰ of necessities below expectation;
  - −3 per 100‰ of niceties below, and +2 per 100‰ above;
  - +3 per 100‰ of luxuries above;
  - −20 extra below 500‰ necessities, and +10 extra at 200‰ or more of luxuries above expectation.
- **Satisfaction** moves 100‰ of the gap to its baseline each month.

**The buildings:**

| | Subsistence farm | Monastery |
|---|---|---|
| a level employs | 10 workers, plus their owner | 10 employees (monks or labourers), plus the priests |
| land per level | 2 usable cells | 2 usable cells |
| coverage | 1 owner per 10 workers | 1 priest per 5 monks or 10 labourers |
| `penalty_pm` | 500 | 500 |
| store | 100 L per employee (about 60 days) | 1,170 L per employee (about 730 days) |
| herd capacity per herding level (§3.14, CK-608) | 25 cattle, 60 pigs, 150 sheep | 25 cattle, 60 pigs, 150 sheep; none (fishing) |

**Current authored annual outputs, at suitability 1000 (CK-608):**

| Method | Output by good in its authored unit |
|---|---|
| Mixed farming | oats 900, barley 150, peas and beans 18, vegetables 96, flax 57, hemp 3 |
| Monastic farming | oats 900, barley 150, peas and beans 18, apples 90 |
| Nunnery farming | oats 777, barley 129, peas and beans 15, apples 78, flax 300 |
| Demesne farming | oats 900, barley 240, peas and beans 18, vegetables 60, apples 60 |
| Monastic garden | vegetables 60, herbs 30 |
| Beekeeping | honey 120, beeswax 30 |

The annual water outputs are in §3.21 and the fuel outputs are in §3.4.
Herd products and recipes retain their own rules.

**Historical r10 output estimates, at suitability 1000:**
- **The farm** (r10, recalculated with herds):
  - **crops:** oats 300 bu, barley 50 bu, peas and beans 6 bu, and vegetables 32 bu: about 7,170 person-days;
  - **the herd at its maximum** (§3.14):
    - beef about 1,100 lb, pork about 970 lb and mutton about 165 lb;
    - dairy about 860 lb;
    - wool about 10 lb and hides about 5;
    - in all, about 2,240 person-days, or about a quarter of the food, as the research suggests.

  That is about 9,400 person-days against about 6,700 needed by a level's people. Middling land (suitability 600–700) feeds them with
  little to spare (vision: "just enough, not much growth").
- **The monastery:** the same staples, plus ale 400 gal, honey 40 lb, mead 40 gal, apples 30 bu, herbs 20 lb and beeswax 10 lb. That is
  more value per head than a farm level. r7's "1,770 against 1,320" is stale (C5); the soak tool (§3.21) gives the real figures.
- **The fishing monastery** (Firm: fish, seabirds and a garden; Proposal numbers): fish 8,000 lb, seabirds 1,500, vegetables 20 bu and
  herbs 10 lb per level a year at suitability 1000. That is about 5,600 person-days against a 10-monk level's need of about 4,500. Sea cells count as suitability 1000 for
  fishing in M9.
- **Timing:** crops are paid at harvest. Fish and the rest are paid monthly, at a twelfth of the yearly figure. Herd products follow
  §3.14.

**The starting population by kind and size** (defaults; per-place overrides win):

| Kind | Size | Peasants | Monks | Labourers |
|---|---|---|---|---|
| monastery | 1 / 2 / 3 / 4 | 150 / 300 / 600 / 1,000 (some have none) | 20 / 50 / 100 / 200 | 20 / 40 / 80 / 150 |
| royal site | 1 / 2 / 3 | 300 / 600 / 1,000 | – | – |
| ringfort | 1 / 2 | 80 / 150 | – | – |
| crannog | 1 / 2 | 60 / 120 | – | – |

- **In all:** about 36,500 people across the 94 places (r17: recounted from the actual places, C5).
- **Pagan pockets:** 4 remote places, each with a pagan peasant pop of 10–20% of the place's peasants.
- **Mayo:** its clergy pop is English.

### 3.13 Starting levels (Firm: guesses at building size, not derived from population)

**The levels** are authored per building, in the scenario's `economy.toml`. Kind and size give the defaults, per-place entries can set
any building (Firm: no strict rules), and every value goes into the guesswork log.
- **Island houses** (`skellig_michael`, `inishmurray` and any other with no usable land) have monastery levels. Their monasteries use
  fishing (§3.4). An island may also have coastal farm levels where the scenario authors them (owner, 2026-11-09).
  - **Starting data fixed for housing** (owner, 2026-11-09: "Fix the starting data"):
    - Skellig Michael: monks 10 and labourers 10, fitting its 2 monastery levels (housing 28);
    - Inishmurray: a coastal subsistence farm of 3 levels (housing 51), 50 peasants, and monks 10 and labourers 10 on its 2 monastery
      levels. This replaces the earlier "Inishmurray authors none".
- **Farms:** where the guesses do not fit the land, the maximum of §3.4 cuts them.

| Kind | Size | Subsistence farm levels | Monastery levels | Storehouse levels (§3.18) |
|---|---|---|---|---|
| monastery | 1 / 2 / 3 / 4 | 8 / 15 / 30 / 50 (0 where there are no peasants) | 2 / 5 / 10 / 20 | 1 / 2 / 4 / 8 |
| royal site | 1 / 2 / 3 | 15 / 30 / 50 | – | 1 / 2 / 4 |
| ringfort | 1 / 2 | 4 / 8 | – | 1 / 1 |
| crannog | 1 / 2 | 3 / 6 | – | 1 / 1 |

- **Pops and levels do not have to agree.** A pop larger than its jobs has unemployed workers, and a building larger than its pop has
  open positions. Both are legitimate starting states. But a level that nobody at the place
  could work is not placed (CK-815, §3.4).
- **Limits still bind.** Each method's levels must fit that method's own limit (§3.4): farming by usable land, and coastal and fishing
  levels by the shared sea budget. Authored levels that fit no method's limit are cut at load, and the load report lists them (owner,
  2026-11-09).
- **No new levels in M9.** A level is added only through construction, funded by the location's investment. That is a separate process,
  not yet designed, and out of scope (§5).

### 3.14 Herds (Firm, owner 2026-11-08; Proposal numbers)

**Herds belong to buildings.** Each farm, monastery and demesne keeps a head count for each species its building type names. The ordered
species list, birth and death rates, slaughter yields, recurring products and emergency-butchering priority are rules data; each building
type supplies its maximum per farming level. The shipped species are cattle, pigs, sheep and horses; only the demesne keeps horses. If pops move, the
herd stays. These are counts, not individual animals, so livestock stays abstract as the vision requires.

| | Cattle | Pigs | Sheep | Horses (demesne only) |
|---|---|---|---|---|
| maximum per herding level (CK-608) | 25 | 60 | 150 | 20 |
| births, ‰ of the herd per year | 500 | 1,500 | 800 | 300 |
| deaths, ‰ of the herd per year | 80 | 100 | 80 | 60 |
| slaughter yield per head | 220 lb beef, 1 hide, 12 lb tallow, 100 lb bone | 117 lb pork, 15 lb bone | 34 lb mutton, 2 lb tallow, 12 lb bone, 1 sheepskin | 1 hide |
| herd products | dairy 72 lb per head per year, by season | – | wool 1.5 lb per head per year, in June | – |

- **Opening:** cattle are kept wherever there is capacity; pigs and sheep each have a 750‰ chance. Horses are kept only at demesnes:
  the six named great kings' seats always keep them, and other courts have a 250, 500 or 750‰ chance for fewer than 40, 40–79 or
  at least 80 nobles, adjusted by `floor((horse grazing − 500) / 4)` and clamped to 0–1000. A named seat without a viable demesne is refused.
  Each draw is keyed by the game seed, place, building, species and purpose. For a kept herd, take two thirds of the maximum times
  `(1000 + grazing) / 2` (rounded down), a seeded spread from 500–1500‰, and a rank factor of 1500‰ at a demesne or 1000‰ elsewhere.
  The product is divided once and rounded down, then raised to one head per farming level and capped at the maximum. The chances,
  thresholds, spread, rank and floor are rules data; named seats are scenario data. A herd not kept starts at zero. Saves restore their
  stored herds; old saves with different rules or scenario hashes are refused.
- **Research:** *Críth Gablach* gives the *ócaire*, the smallest free farmer, 7 cows and a bull, 7 pigs and a sow, and 7 sheep. The
  r10 proposal used a per-level herd a little above that.
- **Monthly, at noon on the 1st, per building and species:**
  1. **Births** are `portion(herd, birth_pm_year × graze_pm × season_pm[month], 10⁹, carry)`, by the season table (§3.19). Births scale
     with the land's grazing suitability for that species (§3.21).
  2. **Deaths** are `portion(herd, death_pm_year, 12 000, carry)`, capped at the herd.
  3. **The surplus above the maximum** is slaughtered at once (Firm). Its meat and hides are output of the building, and are paid out as
     wages in goods (§3.6). What does not fit goes on by the order of §3.6 and only
     then is lost (CK-661).
     - **When a level switches method (CK-409, §3.4)** the maximum drops with the building's farming levels, and the animals above it
       are slaughtered that day and paid out by payday's split, with no second payday and no wage posted.
     - **Founders (owner, r118):** where a switch gives a building with no animals of a kind a method that keeps them, the herd starts
       with two head for each level that keeps animals, no more than its maximum. They are taken from no store and no other herd, and are
       counted as arrivals in the production pass's ledger, not as births.
  4. **There is no seasonal cull** (Firm).
- **Dairy** is set by the herd's size, not by workers or levels (Firm). Each month it is
  `portion(cattle × 72, season_pm[month] × cov, 10⁶, carry)` whole pounds, where `cov` is the coverage multiplier in ‰.
  - The data stores the annual amount as 72,000 thousandths of a pound. Product carries are saved separately for each building,
    species and product, so products of the same good never share a fractional remainder.
  - Because the season's shares sum to 1000 over the year, a constant herd of one cow at full coverage gives exactly 72 lb a year.
  - r10's denominator of 12,000 was a defect that gave 6 lb. The seasonal table (‰ of the year) follows the research (dairy from May):

  | Jan | Feb | Mar | Apr | May | Jun | Jul | Aug | Sep | Oct | Nov | Dec |
  |---|---|---|---|---|---|---|---|---|---|---|---|
  | 20 | 20 | 40 | 80 | 130 | 150 | 150 | 130 | 110 | 80 | 50 | 40 |

  Each month's figure is that month's share of the year, and the shares sum to 1000.
- **Every product is whole units.** A seasonal product uses `portion(head × amount_milli, season_pm × cov, 10⁹, carry)`; a product
  paid in one month uses `portion(head × amount_milli, cov, 10⁶, carry)` in that month. Slaughter yields whole units per head. Fractions
  stay in each product's saved carry, so a store only ever receives whole units.
- **Emergency butchering** follows the separate priority in the species data. The shipped order is pigs, sheep, then cattle; only a
  species yielding a good with positive hunger value is eligible, so horses are never emergency butchered. Every authored yield is
  paid in order and any pop surplus passes on at once (§3.6).
- **Coverage applies to herd products too,** because an unmanaged herd is poorly kept (Proposal): births, dairy and wool are multiplied
  by the coverage multiplier.
- **Replenishing and the standard level** (CK-430, trade part A; owner r163): a herd keeps a standard level, 700‰ of its maximum
  (`herd_standard_pm`), `⌊maximum × 700 / 1000⌋`. The herd offers the animals above it and its owners want the animals below it, each
  split among the owner pops by their owner positions as a building's spare stock is. Live animals are goods in the daily swap
  (CK-391): whole units, no market capacity, priced at the place and moved by its orders (the want is a buy order, the offer a sell
  order), ranked after food and fuel and before the comforts. An animal never enters a pop's store (its limit is zero): a head received
  joins the first herd, in building order, that the pop still wants it for. What is paid for a head goes once into the communal stock
  of the building whose herd gave it, and a swap whose payment that building cannot store is not made. The opening's two thirds
  (`herd_start_share`) is the opening only, not a keep level. A job's want for an animal, holding it and giving up are the next
  part (CK-431).
- **A household's own animal for its own vehicle (CK-731).** A vehicle order may take the household's own heads out of a herd whatever its
  standing asks and the herd normally keeps: its share of the unlocked heads and of those all the herd's owners have in harness, less
  what it has in harness itself. Trips, sales and the market keep to the standard level and the standing reserve. In harness are the
  heads its vehicles were built with and those its vehicle orders hold until they are given up. They count whole for its standing,
  beside its share of the herds. The living teams of vehicles given at the start count
  too (CK-882).
- **Tallow (CK-724).** A butchered cow gives 12 pounds of tallow and a sheep 2, beside meat and hide,
  so that a butchered animal is worth more than a living one (owner, 2026-12-24). Clergy and
  nobles burn tallow or beeswax for light and keep a store of 240 days (CK-728, CK-729; economy design
  §3.7 step 6). It counts toward niceties. Peasants and labourers have the hearth's light.
  A butchered sheep also gives the wool grown since its flock was last shorn: none just after
  shearing, about half a fleece half a year on.
  Tallow is also a fuel, with the heat of 2.4 times its weight in wood: at the rules' prices the
  hearth burns it last. It does not spoil. Soap boilers boil spare tallow into soap (CK-820, below).
- **Bone and sheepskins (CK-802).** A butchered cow gives 100 pounds of bone and horn, a pig 15 and a sheep 12 (owner, 2026-12-27). Half of it is
  gone in 90 days. A butchered sheep also gives its dried skin without the wool, which is paid out as wool. Tanners make
  leather of skins and hides, and nobody wears them raw (CK-812). A boat cannot be covered with skins.
  - **A tool needs a handle:** two pounds of bone or a twentieth of a load of hardwood, whichever is cheaper that day. With neither, the smithy makes
    no tool and takes no iron or charcoal. Both figures are guesses.
  - **Either material may be bought.** The class `handle` is marked `alternatives` in `economy.toml`: a building has room for each member as if that
    one filled the whole need. How the order is split is in `markets-storage-and-diets.md`. Wood the building wants for something else is taken off
    the offer first.
  - **At the start** all of Ireland holds about 317,000 pounds of bone, two thirds of it in homes, because little uses it yet.
- **Boiling bones (CK-809).** The method `bone_boiling` takes 20 pounds of bone, a tenth of a day's work and 272 thousandths of a load of hardwood, or as much heat of another fuel, for
  one pound of tallow. The work and the heat are guesses. It is marked `fuel_after_homes`:
  - **The homes come first.** Before the day's work the building asks once whether every owner's home has a month of its year's heat, by the line the evening's draw uses. The home's own tallow
    counts, what it has set aside for comfort does not. If one is short, the boiler does nothing that day, even when fuel comes later. A building without owners passes.
  - **Only spare fuel.** It burns hardwood, brushwood, turf or dried manure that lie in its building in the morning and that no other purpose there claims; never tallow. Fuel that comes at noon
    waits for the next day. No fuel is ordered, reserved or given room for it. Bone is ordered as any input is.
  - **When work is weighed,** the look of a day takes that morning's answer. Of the fuel spare in the morning, what is still there and free must do for the whole year looked at, and counts once. If a home was
    short, no boiler is weighed. The look pays for the wood that is burnt, not for whole loads, and the place then wants that much more heat. A boiler where fuel gathers slowly is therefore worth more
    than the look says.
  - At the start no building has one. The year before the start treats a boiler as a pan (CK-697).
  - **Who does it.** The butcher's job, or the peasants' labour on a farm, by the order of kinds of that job (CK-818, CK-821): labourers and then monks or nuns at a monastery or nunnery, for butchering, salting
    and boiling alike, and peasants and then labourers on a farm.
- **Boiling soap and washing (CK-820).** `bone_boiling` carries a second recipe: `1` pound of tallow, a tenth of a day's work and `27` thousandths of a load of hardwood heat of spare home fuel for `1` pound of soap (`1.3` niceties, `40` base price, no spoilage).
  - **Only what pays per fuel.** Each spare home fuel fires soap only when the fuel's heat cost is strictly below `price(soap) - price(tallow)`.
  - **Light comes first.** From free whole and opened tallow left un-claimed by the building's other purposes in the morning, soap may use only what exceeds the owning homes' shortfall to one month of personal light (each owner's `near` light minus held light, converted at tallow's light supply) plus the month of light that a religious house keeps for its services (CK-801). Opened light, and goods that burn before tallow, count towards that month first, and tallow that other work claims is not taken off twice.
  - **Morning lock and zero procurement.** Neither tallow nor spare fuel is ordered, given storage room or reserved for soap in supply plans. Both passes of the day and the yearly look respect the morning's spare fuel and soap tallow allowances and leave no heat credit from soap's tallow in the look (`burnt_heat`), while valuing both boiling recipes together after other work in `switching/downsize/valuation.rs`.
  - **Washing at the start.** Monks and nobles burn `5,500` millionths of washing a person a day and keep `240` days of soap (`15`‰ and `11`‰ of niceties, taken from ale); labourers and peasants keep and burn none. At the start no building boils soap and no home holds any.
- **Hand milling (CK-877).** Farms, monasteries, nunneries and demesnes can have a level of `hand_milling`, one unit with one `miller`. A day's work grinds 20 kg of grain.

  | Grain | Days of work | Stone | Makes |
  |---|---|---|---|
  | 1 bushel of oats, 14.5 kg | 0.725 | 29/40 of a thousandth of a load | 5 bags of oatmeal and 1 sack of husks |
  | 1 bushel of barley, 21.8 kg | 1.09 | 109/100 | 5 bags of barley flour and 0.7 of a sack |

  - **Nothing is lost.** The goods weigh what the grain weighs, and the bags hold all its food. The husks hold none for people. The data are refused if this does not add up.
  - **Only to order.** The method is marked `made_to_order = "flour"`. Each day the building is told who wants how many bags, and works down that list (`ToOrder` in `to_order.rs`). It begins no bag that has no room to go to, in the home that ordered it or in the building's own store; then the next order has its turn. The room that the grain leaves when it is opened counts. An order takes room only for what its grain, stone and time really allow, so one without grain leaves the room to the next.
    Milling is planned once a day, in the morning, and is the first work of a place after the noon market, before any other building works. The mills go one by one. Each looks at the homes as they are then, with the bags that the mills before it have promised them, drops the bags that no longer find room, uses its grain and stone for the rest and puts its goods away. Nothing is planned in place of dropped bags: the miller's time for them is lost, and the order comes again the next day. In the mill's own store only the sacks that the milling itself opens make room.
    Without an order it takes no grain, wears no stone and makes nothing. Nothing sets orders yet, and the game makes no such level, at the start or later. So no forecast counts any milling, and no building buys stone for it: both come with the next parts of the milling line.
  - **Parts of a bag** stay with the home, or the sale, that they are made for, through paydays, pauses and saved games. Husks collect in the building until they fill a sack. When the last quern of a building is
    given up, what it had begun is lost.
  - **The stone is the quern.** One load of 100 kg does 1,000 days of work, whatever the grain and however many levels share it. Without stone nothing is ground. What payday used to forget of an input that was paid for and not yet used is kept here.
  - **No iron.** `worker_tools_milli` says how much of a tool a worker of a method wears out in a year, 100 thousandths where the data do not say. Millers have none, work at full speed without iron tools and do not
    change what the others need.
  - **A poor building** (condition under 60 %) grinds more slowly. Other work loses part of what it made instead.
  - Only the field hands count for the crops of a mixed field now. Before, a weaver or tanner at the same farm made the field look less fully staffed and cost it part of its harvest.
- **Weaving and tanning (CK-812, CK-813).** Farms, demesnes, monasteries and nunneries can have weavers and tanners, one unit and one worker each. The amounts, work and
  prices are guesses set for balance.

  | Method | Material | Days of work | Makes |
  |---|---|---|---|
  | weaving | 3 lb of wool | 29 | 2 lb of woollen cloth |
  | weaving | 4 lb of flax | 81.175 | 3.4 lb of linen |
  | weaving | 1 lb of hemp | 18.7 | 0.85 lb of linen |
  | tanning | 1 hide | 2 | 10 lb of leather |
  | tanning | 1 sheepskin | 0.5 | 1 lb of leather |

  - **Who works.** On a farm peasants and then its labourers, on a demesne labourers only, in a religious house labourers and then its own clergy. Neither job prefers women or
    men. The weaver spins too, and the tanner's bark is part of the work.
  - **What is worn.** A pound of woollen cloth lasts one adult 225 days, of linen 150 and of leather 80. Wool, flax, hemp, hides and skins are not clothing.
  - **What is worked first** is the material in store whose product is worth most for a day's work: wool, hemp, flax, and hides before skins at base prices.
  - **What is bought (CK-813)** is the material that leaves the most for a day's work, its own price taken off: wool, flax, hemp, and hides before skins at base prices. How an order
    is shared between them is in `markets-storage-and-diets.md`. The same preference holds for every method with several recipes.
- **Manure (CK-739).** Herders gather manure from the animals they tend. At full care a horse gives thirteen bundles in a year,
  cattle nine a head, pigs two and sheep one. It dries for fourteen days at the building. A ten-kilogram bundle gives the warmth of
  five kilograms of hardwood. People burn it after wood and turf and before tallow. It keeps out cold but gives no extra comfort. The
  choice of levels at the start does not count it. It is also a fertilizer, but for now nothing takes it to the fields, and
  burning it has no effect on crops.
- **Night soil (CK-875).** Every home makes night soil from what its people eat: one load of 20 kg for each 1,000,000 kcal, about
  50 grams a head and day. It costs no work and needs no building.
  - **When.** Once a day, after the supper and the last helping, from all that the home ate that day. A lord's meals at his clients'
    count for the lord's home, because his people ate them. Meals on a journey make none. What is left under a whole load is saved
    with the home and counts the next day.
  - **Where it goes.** Into the home's own store, which keeps four loads a head. Only the loads that do not fit go on along the
    owner's order of surplus goods, and what finds no place is lost and counted as lost. New loads begin to age the next day, and
    lose 0.19 % a day.
  - **People who move** take their share of the unfinished load by heads. The odd calories go by the largest remainder, then by place
    and pop. In the new home it joins what is there, and may fill a load. When a pop dies out its unfinished load is gone.
  - **What it is for.** It is a fertilizer and nothing else: it does not burn, and no home wants it. For now nothing takes it to the
    fields.
- **Cattle at the start, up to the dairy share (CK-715).** Each cattle herd a building keeps at the start gets
  its milkers, where the place's food allows. Then the place takes more herds, each with its milkers, one at a time,
  while its milk is under the dairy its people's diets ask for. Each building first takes its part by its free
  units; what still lacks goes to the building with the most. A herd or its milkers are kept only if the place then
  makes at least the food it needs, or is short by less than before. That test counts everyone, nobles and
  their labourers too: fresh food only in the month it comes, kept food only as far as people may hold it, and the herds
  the start really draws.
- **A trader pop that dies out (CK-723).** When a pop's last person dies, its trade jobs that have not started are given up and end. Their
  goods join its estate, and their animals go back to its own herds as far as there is room; any head left is slaughtered, and its meat and
  hides join the estate. Its vehicles pass on when the estate is released: to the living pop with the largest share
  in a church building of the place, otherwise to the first living peasant or labourer pop in the order of alms.
- **A last person who marries out (CK-725).** When a pop's last person marries into another pop, its trade jobs that have not started
  end as at a death. The person takes along at most one person's pack and the load of one vehicle that one person can crew (the largest),
  dearest goods for their weight first by the old place's prices, and the pantry and salt whole. What the new home cannot take follows the
  overflow route there. What is left behind follows the overflow route at the old place, and the other free vehicles pass on as a dead
  pop's do. A started job and its vehicle stay as they are. Pantry food that leaves a place between noon and supper is counted in
  `SupperPlace::pantry_left`.
- **Expeditions** (CK-432, trade part C; spec `trade4-spec-r4`, section 7): a trade job (a plan's vehicles, cargo, animals and supplies)
  starts when its goods are gathered, its people are at home and willing and every leg of both ways assigns; its stockpile then
  becomes an expedition, saved in its home place's trade state. The plan is given (part D, below, chooses it).
  - **Legs.** Each leg of the way out and the way back is a mode (land or water), the work and speed of each stretch in the order the
    stretches are travelled, and the fixed delays with where they lie; a leg takes the sum of work over speed plus the delays, where each
    profile speed is scaled by the pace over 1000, rounded down, at least 1 (rule 6). Position is the leg and the exact progress through it,
    so the part of an hour a leg leaves over is carried to the next. Progress counts the leg's pieces (each stretch walked, each delay waited)
    weighed at the walking pace, so a change of pace (the supplies running out at noon) changes how long each piece takes and never where
    the expedition is or how much of a delay is left; the point on the map follows the movement, not the time, and a waiting expedition
    stays at the way's frozen end (the plan's arrival point where the way has no leg):
    the stretches are walked in order at the pace held, a landing's or a boarding's delay is waited out at the shore (the start or the end
    of its leg), a tidal stretch's wait is waited out at its start for the tide (below), and a ford or wade is spread along its stretch, so a leg of two speeds is not placed by the share of its hours. `travel_network`'s `expedition_route` builds the legs from CK-402's quickest itinerary, clipped at 2 km from each
    centre by a search in whole numbers (CK-494: the samples, the path's bends and the nearest point of each straight piece, so a shallow
    crossing between samples is found; every test is decided exactly, by whole-number arithmetic 256 bits wide where it needs to be, so the cuts, the
    legs, the frozen path and the arrival are those the exact clipper makes, and a way the whole numbers cannot hold, such as a cut that is not a whole
    number of millimetres, is trimmed by the exact clipper, which stays), **on land joined to the place** (CK-489): a trader has arrived only when within 2 km of the place with no
    crossing between (a *crossing* is a water way, a strait, a tidal stretch or the delay of a transfer, a boarding or a landing; the
    walked approach of a transfer, and fords and wades, are land). The way ends at the first point within the radius **after the route's
    last crossing** (where the route ends when it ends with a crossing), and starts at the first point at or over the radius from home
    **or where the route first leaves land**, whichever comes first, so no crossing is ever cut off by the straight-line radius: a trader
    on the mainland shore within 2 km of an island place boards, crosses and lands (or waits the tide) before it has arrived. Every
    crossing between the two cuts is on the way whole: one of no length, one at a cut, one charged no time (a tidal stretch whose tide is open in every hour of its sample), a
    boarding or landing delay counted in full and a tidal stretch with its whole worst wait, not a share. A way with a crossing is a way of its
    own legs, never the way that stays within the radius: the opening's nearness reads its hours and an expedition is given it (a way of
    no time, and its refusal for an expedition, remain for a route with no crossing that never leaves the radius). The values of the
    delays and the choice of route are unchanged; at pace 1000 a way takes CK-402's hours with the stretch's worst wait for a tidal stretch's tide wait (CK-493), to within what its work and delays are rounded by: each term's work and each leg's delay is made in whole millionths of its unit, rounded once, so a way's hours at a pace differ from the exact trim's by at most half a millionth of an hour for each delay it holds and, for each term, half a millionth of the work's unit over the term's speed at that pace (CK-494). A leg timed with whole millionths is timed in machine whole numbers, exactly the fraction arithmetic's value, falling back to the fractions whenever a term or a sum cannot be held. A clip keeps what lies on the kept journey: a
    water leg's work step by step at each step's own speed, a landing's delay at the shore. The one approximation is a land stretch's
    wades and fords, whose positions the data does not give: they are kept in proportion to the length of the stretch
    kept (a tidal stretch is a crossing and is kept whole with its worst tide wait, CK-489, CK-493). A delay-only transfer (as at a strait) needs no carriers of its own and takes the mode of the leg before it (the one after it when it is first). Each leg freezes the points of its path, every bend of the network among them with its distance along the leg (and a point every
    100 m where no bend says otherwise), so a saved expedition is placed on the network's own line, not across its corners, and the same after a
    reload whatever the network becomes.
  - **The tide (CK-493).** A tidal stretch (a place marked `offshore_at_high_tide` joined to its landing) is no longer a fixed six-hour
    wait: it is open or shut by the hour, and a party enters it only while it is open. The tide at a place is computed from the game's
    clock in whole numbers and never saved or loaded (`crates/sim/src/tide.rs`): the sum, over the `[tide]` components of `travel.toml`
    (eleven shipped, the standard speeds of M2, S2, N2, K2, K1, O1, P1, Q1, Mf, Mm and Ssa with placeholder strengths), of
    `weight(kind, latitude) x strength x cos(speed x hours + turns x longitude)`, where the weight is the idealised ocean's (twice-daily
    waves `twice_daily_gain x cos^2(latitude)`, daily `sin(2 latitude)`, long `(3 sin^2(latitude) - 1) / 2`), turns are 2, 1 and 0 and the
    cosine is the table of the weather rules the game is played under (millionths at tenth-degree steps, read from the same asset root
    by the planning and by the party's movement, and held to the weather rules' own range of ±1,000,000) interpolated linearly. A game with no weather rules has no tide: its travel rules are validated all the same, and a scenario with a tidal stretch is refused at the start rather than played with every strand open. Every division rounds to the nearest
    whole number, a half going away from zero, so the tide is the same on every machine. A stretch is **open** in an hour when the
    height at the place it serves, times 1000, is at or under `open_thousandths` times the place's greatest height (0 is the middle level);
    `twice_daily_gain_thousandths` (3000, the owner's "B is fine for now") and `open_thousandths` are the owner's to set (the rules load refuses a gain over 10^6, a strength over 10^9, a speed over
    3.6 x 10^11 millionths of a degree an hour or more than 256 components, so that no product of the arithmetic overflows or saturates), and the
    strengths are placeholders to be checked against a primary table. Real coasts, currents and shallow-water components, a moon and the
    boats' use of the tide are out of scope.
    **The hours the expedition panel shows (CK-711).** Where a tidal stretch is still ahead, the hours left are found by walking the coming hours with their real tides, at the
    present load and pace, for at most 30 days (720 steps); beyond that, and with no tidal stretch ahead, they are the hours planning counts. So a party waiting at a
    shut strand shows the same arrival hour until it arrives, as long as its pace holds. On the way out, the hours travelled are those since the trip's first hour of travel. On the way home
    they are reckoned from the part of the way already behind it, not from the day it arrived, however long it stayed to trade. The total is the
    hours travelled and the hours left together. Planning still counts the worst wait.
    **Movement plays the real tide.** A party about to enter a tidal stretch, from either end (on the way in and on the way out), waits
    where it stands while the stretch is shut and enters in the first hour it is open. It enters during a tick only if the stretch is
    open in that tick's hour and the party still has some of that tick's travel left when it stands at the stretch (a stretch of no
    length too), so a party that reaches the strand with the hour's travel used up waits for the next hour's tide. A crossing under way
    goes on when the stretch shuts. Waiting hours are hours of the trip: the limit, the supplies eaten and the wear count them as they
    count the hours of a walk. The opening's staged history reads the tide of each hour it plays, the last the hour before the first tick,
    and the first live tick reads its own hour: no hour is read twice. A party that has set out and has not moved because the stretch that
    is its next leg has been shut since (a departure at noon from a tidal home, out or homeward) is a valid saved state, on its way and not
    waiting at its destination.
    **Planning counts the worst wait.** The sample of a stretch is the 8,766 hours from the scenario's start and its worst wait is the
    longest run of shut hours in it (a run counted within the sample only), worked out when the routes are prepared and never stored.
    Everything that plans reads the stretch as its walking time plus that wait: the route search and the store's whole seconds, the
    trimmed way's hours, a look's limit, supplies and wear, the opening's nearness; a round trip counts it twice. A trip played with the
    real tide may run ahead of its plan, and a later year can hold a longer shut run than the sample's: the party goes on waiting and
    eating, and if its supplies run short it goes on as any expedition short of supplies does. A stretch shut in every hour of the
    sample cannot be crossed in planning: no route goes over it, a place joined to the rest only by it has no destination and is none, and
    every other route stands. The fixed `tide_thousandths` of the travel rules is removed and refused as any unknown key is.
  - **What moves, and the pace.** On land the vehicles with a pace move and a boat rides whole in one of them; on water the boats move and
    the land vehicles and live animals ride; on foot each person's pack is a carrier. Items go first-fit by decreasing space, then weight,
    then kind and number, into carriers in kind order. People are assigned the fewest crew of each moving vehicle, then the drovers
    (one for each 20 driven animals or part, land only), then spare people up to the full crews; anyone left walks. The pace is the
    least of each moving vehicle's (base, lowered by its own load by up to 250‰ and by its own crew down to 700‰, each rounded down), the
    walkers' and the driven species'; half of that when the supplies are gone. It is reckoned at leaving, at a change of what moves, at
    turning back and when the supplies run out. A load is packed when it is loaded (leaving home, and turning back with the return
    load); as supplies are eaten or worn their units come out of the last carriers holding them, so a transfer never packs the smaller
    load afresh, which first-fit does not promise to fit, and a load that packed makes every leg ahead.
  - **The hour.** Each trade hour, after builds complete and before jobs start, expeditions move one hour, arrive and unload (11c.1).
    One that arrives by 11:00 takes part in that noon's exchange and starts back in the same noon; one arriving in the noon hour waits
    for the next. At home it unloads in the hour it arrives: receipt, then the general overflow rule, live animals by 11b.1 rule 1 (an
    animal nobody can take stays on offer in a held job, joins its holder's herd in the first hour one has room (CK-719), and is
    slaughtered after the set time), its people home and its vehicles free.
  - **The exchange.** A waiting expedition is a row in the day's book: what it carries to trade is its spare, what it is to bring home its
    want. It is a claimant in the scarcity shares like any pop, with the wealth of its pop at home and aboard at this place's prices; it
    starts its swaps first, in the order it arrived, at the place's prices, spending no capacity; in a pop's turn, for each want, the other pops are tried first and then the waiting
    expeditions in arrival order, with no capacity spent on either side, so a pop whose capacity is used up still tries them and one that
    owns nothing has no turn. Visitors are partners only in their destination's local exchange. Whether a place's stock is one pool or two
    (visitors' and pops') is fixed when the exchange opens and kept through both passes, whoever has stopped claiming since. A swap is made only up to an amount that itself still assigns
    on every leg home (first-fit is not monotone, so the amount is tested, not assumed). It then loads what it traded for, its unsold cargo as far as it fits (worth most for its bulk first), gives
    the rest to pops that want it and have room (the neediest first) and throws away only what nobody takes.
  - **Away.** The people of an expedition are held (they cannot be hired, recruited or moved), neither breed nor die at the monthly
    step (births, deaths and recruitment count the workers at home), eat from its supplies at noon (a person-day each, whole goods
    opened as a pop's eating does) and not from their pop's ration, and count a day away at each noon for the building each is taken
    from. A vehicle uses up the units of wear its kind's rules give (one for the shipped kinds) from the supplies, as far as there are any, for each 720 hours it moves: the hours each moves in a tick are those spent on
    legs of a mode it moves in, so the tick that crosses a transfer wears the cart and the boat each for its own part of the hour, and the
    part of a unit not yet worn is kept exactly, through saves.
  - **Wages.** A hired hand is paid for the days of the whole trip, worked from the ticks the simulation will run: the expedition first
    moves at the tick it starts in (a job started in the noon's daily step) or the next (one started in the hour's step), arrives at the
    tick its outbound travel ends, trades at the first noon whose 11:00 cutoff it met, and is home at the tick its return ends; the
    days are the hours from the start to then, rounded up, at least one. Times are checked and a trip longer than the calendar holds
    is refused at the order and in a save; no plan holds more than 4,194,304 units of a good.
  - **Saves.** The expeditions, their plans and positions are saved and checked against what a reachable game can hold, each checked
    quantity derived by the functions the simulation runs (the pace by its own reckoning from the load as packed and the supplies aboard
    when it was last reckoned, which are saved with it; the noons it has been fed at by the noon the daily step runs and whether it left
    in that step, which is saved; its supplies gone as the feeding sets them;
    a head on offer and the yield of its slaughter against the heads put on offer and the clock, a saved state's clock being the
    hour whose systems have not yet run, so a head is still on offer at the due hour's own clock); the next
    expedition number is saved with the others.
- **Choosing a trade** (CK-433, trade part D; spec `trade4-spec-r6`, section 8 with rules 11b.4, 11c.3 and 11d.2, and design-trade-r5 3.5):
  every pop is a trader; it looks at the places the network reaches, plans a trip to each, and makes the best a job. CK-433 originally
  left looks off while the application opening was being built. CK-588 enables looks in the shipped rules (`[expedition] looks = true`)
  and runs the first looks during the opening described in part F. The yearly references will move when the owner regenerates them.
  - **When it looks (r134, r158).** Each pop's last look and a pending rest look are saved (`PlaceTrade.looks`). A trader is due in the first
    hour when it has never looked (a pop with no look looks in the next hour; after part F only a pop made during the game), when 720
    hours have passed since its last look (`look_hours`), when its pending rest look's hour comes (an expedition of its unloaded and 12
    hours, `rest_hours`, have passed), or in the hour a vehicle it was building is done. Coincident triggers make one look; any look sets
    its last look and clears the pending one; unloading sets the pending look to that hour plus 12 unless an earlier one is pending (so a
    return at hour 100 gives one look at 112 and none at 113, and a 720-hour look at 105 clears the 112 one). Looks run after the hour's
    builds, expeditions and starts, in the order of places and then of pops, so a look sees the holdings and prices of that hour, and
    a job a look makes that is ready (its trader held everything) starts in that hour. `run_trade_hour_with_looks` is that hour; each
    look is whole, so an error leaves the looks before it.
  - **What it wants (item 1).** Its deficits against its targets, less what the plans under way will bring it and less what it can spare of the good
    itself, its share of its buildings' stock included (CK-703): a good is wanted or spare, never both. What it can take out is its spare less its deficit. Necessities first (food
    and fuel), the biggest share of the target first; a trader holding under 20 days of food (CK-677) plans for food only (T6). A trader
    considers only places within its type's travel limit (`limit_hours`, CK-461: peasant and labourer 48, clergy and noble 144, a day each way and three days each way). The limit measures the **travel hours**, the clipped way out plus the clipped way back, each at the pace its load gives; the wait for the noon exchange is not counted. The trip with its wait is kept beside it for the supplies, the days away, the ties between destinations, the trace and the trips a year. A type with none does not trade.
  - **The neighbourhood and the routes (11d.2 rule 3; CK-465, CK-478).** The destinations of a home are the places of its
    **neighbourhood**: those other than home and its neighbours within **the store's distance** of it (CK-487: worked out from the rules, not set) by the ground distance the
    game measures between two places (`ground_distance_m`), the same in both directions, that the network joins to it for the kind of travel.
    **The distances (CK-487).** The top speed `V` is the greatest, over every travel profile, of each speed it has (every level of path and road at full
    condition, a river, a lough, the sea) times the fastest pace of its mode over 1000, in whole metres an hour rounded up (shipped 2,860: a road of the
    top level, 2,200, at the covered wagon's 1,300; the greatest on water is the currach's at sea, 2,000). It is flat open ground with no delay and the best
    stretch the rules can describe; whatever can only slow a trip (a load, a crew, a climb, the ground, a boarding, a landing, a tide) is left to the time
    checks, and a rule that can raise a speed (a current downstream, a wind) is counted in `V` at its most favourable by the change that adds it. A limit
    of `L` hours reaches `ceil(L x V / 2) + 2 x visit_radius_m` metres (shipped 72,640 for 48 hours, 209,920 for 144): out and back at the top speed in a
    straight line between the two visiting radii. **A look's first filter** is that distance of its own limit by `ground_distance_m`; then the quick first
    test (CK-478 rule 8) and the look's own test. **The store's distance**, the same for every home, is the greatest, over the kinds of pop that have a limit,
    of that distance and of the opening's `ceil(999 x L / reach_pm x W) + 2 x visit_radius_m` (`W` the top speed at pace 1000); with no limit at all it is
    nothing: the neighbourhoods and the store are empty, the rules load, and no look and no opening goods ask for a limit that is not there. `reach_km` is
    removed from `travel.toml` and refused. The distance is **a rule of the game for every reader of the routes** and not a screen to be proved: a place beyond
    it is not a destination of that home, also where the network would bring it within a limit, and the opening's fleets follow it (a noble's barge is
    given when a barge alone reaches another place within it and comes back). Each reader keeps its own question: a look and the fleets ask for the places joined both ways, the
    opening's nearness for a way out alone. Within the neighbourhood every reader's own test decides from the trimmed route's hours, as before.
    The route to a place is the **usual route** of its **kind of travel** (CK-465: the party's profile, whether it is a boat alone and the
    modes its shape allows in that direction), chosen on **whole-number times**: each transition's time at pace 1000 on the stretches'
    states of the moment is rounded once to a whole number of seconds (halves up; a transition of no time stays 0) and the search adds
    whole numbers (`ck_sim::route_search`). Ties are broken by the search's existing order after the time (the number of legs, the legs'
    keys in the order travelled, the water steps, then the state and transition it ends with; trade4 11b.3 rule 10), so the choice is the
    same on every machine and every run. This is the one permitted difference in which route is chosen: it is the exact search's route
    except where two ways are within the rounding of each other (a test holds it to the exact quickest plus a second for each
    transition). The search of a home, in each direction, goes on until the route of every place of its neighbourhood is final, or the
    network has no more to give: it stops at no travel time and is not kept inside the circle (a route may leave it and come back), so a
    place of the neighbourhood gets exactly the route a search of the whole network gives, and settles no more than that needs. The way
    back is turned round as before, so a way is reckoned in its own direction. The times are whole seconds in a `u128`, and a graph whose
    seconds together would not fit one (rules that admit delays beyond 10^38 seconds) is searched with the same rounded weights as integers
    of any size, so the same route is chosen by the same order. A home's search out works every place of its neighbourhood the network
    reaches from it, and its search into it every place that reaches it (the opening reads the way out alone).
    **The quick first test** (CK-478 rule 8; `screen_margin_hours` in `travel.toml`, a placeholder of 6 that the owner sets) leaves a place
    out before any way is trimmed, by one whole-number comparison on the store's seconds, centre to centre and untrimmed. A **look** with a
    limit of `L` hours is given, for a party, the places the network joins to home both ways whose round trip, the least stored seconds out
    plus the least back over the party's kinds of travel, satisfies `(out + back) x 1000 <= (L + margin) x 3600 x U` (`U` the greater of the
    fastest paces; the noon wait counts as nothing). The **opening's nearness** leaves a party's way out to a producer out when its stored
    seconds are over `ceil(F x 3600) + margin x 3600` (`F` the greatest clipped time the opening gives a share for at that home), each party by
    itself, and a producer every party of which is left out gives nothing. It is **a rule of the game and not a bound to be proved**: a place
    left out is not a destination of that look, also where its trimmed way would have fitted (the stored time runs centre to centre and a trim
    is shorter by what lies within the two visiting radii, which the margin allows for); a place it keeps is worked exactly as before.
    **One store** (`game::route_store`, in memory and not saved): every route the game holds is in it, of one type, in two sorts. The
    **usual** routes are worked for **every place** of the scenario as a home, whether or not it has a trader, for every kind of travel
    the rules can make, in both directions, **side by side on all the processor's cores** (Rayon: each item reads the network and writes
    only its own result, draws no random number and touches nothing shared; the results are gathered in the order of the homes and kinds,
    never in the order they finished, so the store is the same whatever the number of threads), before the opening's first looks, after a
    load, and again when a stretch's state changes (a request never sees routes of two states). A way is **trimmed** (the clip at the
    visiting radius of each place, rule 10) once, the first time it is asked for, and kept until the usual routes are next worked again.
    **Temporary** routes belong to the caller that asks for one (point to point, for a kind of travel): the store adds one when it is asked
    for and deletes it when it is given up, and it stays as it was worked out through any working again of the usual routes; nothing in the
    game asks for one yet. A chosen plan holds its own copy of its legs (the route evaluated is the route frozen), saved with the game, and
    never refers into the store. A look with no place left keeps its reason: "no destination" when the network joins home to no place but a neighbour, "no
    destination gains within the time limit" when it joins one that the quick first test left out. A loaded game's routes are worked from
    its saved stretches beside the running game's and put in place only when the load commits (a refused load leaves the running routes as
    they were). The application's `trade_ways` reads the store (`NetworkWays::prepare` works every place; the game's trade hour and the opening prepare as soon as a stretch changes).
  - **The plans tried (rule 12).** On foot with 1 to 4 people (`foot_people`); or one land vehicle of each kind the trader has free (the
    lower number of two equal ones) or could build, alone or with one boat of each kind it has free or could build, each with its full
    crew or its fewest; and a boat alone, whose way must have no land leg (11c.3 rule 10). A plan that needs vehicles the trader lacks
    is possible only if they can all be made at home now (CK-731) and the year pays for them (below). Every part must be the trader's own, as its
    order would take it, or on offer at the place and not lacked by a waiting job there; and what the trader has left to offer, once its own parts
    are set aside, must be worth what it has to buy. Named goods and animals come first; each category is then filled with the one good that costs
    least of those there is enough of, and the order asks for exactly these goods.
  - **A plan worked.** The wanted goods are the first tier the destination can give, each as much as is wanted and can be had there:
    what the households that want something the trader can spare hold over their own wants (CK-716; what other plans have spoken for there taken out, item 9). The cargo out is the trader's
    spare goods that those of them want who hold some of the wanted goods that fit the way back, worth
    most for their bulk first, as much as the legs carry with the supplies aboard and no more than pays for the wanted goods that fit the way back (CK-683). The supplies
    are found by a fixed point (11d.2 rule 4): the supplies for the bare trip, then the trip's duration with those aboard and the
    supplies that needs (food for every noon it eats at, the food that costs least for its hunger at home prices among those its carriers can take on every leg (CK-683), and each
    vehicle's wear), until
    what is needed is no more than what is aboard, at most eight times; the quantity dispatched is that last one and every check uses it:
    both ways' itineraries (the usual route of the plan's kind of travel, never searched again for a load: each leg is timed at the pace the load gives on its own mode, and a load that cannot be carried on a mode the route has a leg of leaves the plan without a way, never moved to the route of another kind), the arrival hour and
    the noon cut-off (arriving at 12:00 waits for the next day's noon), the round-trip limit (the clipped way out, the wait, the clipped way
    back), and weight and space on every leg. The exchange at the destination is worked forward on a copy of the place (the real exchange
    with the trader as its visitor), and when several goods are wanted the worth received is divided among them in the ratio of their
    deficits and the exchange worked again; the way back is the usual route home of its kind, timed at the pace of what it really carries. People are the trader's own
    first, the rest hired from the cheapest pop with enough at home at the wage the job would pay.
  - **The gain and the choice (items 7, 8, 10; rule 13).** The gain is the worth to the trader of what it receives less the worth to it of what
    it gives up (swapped, given away or thrown away; cargo that comes back counts for nothing) less the running cost (what the vehicles wear and the food the people eat, at
    home prices, the wages, and the work its own people miss at the pop's posted wage); a vehicle's cost is not in it. What it receives counts at its
    willing price and what it gives at its asking price, as in the market at home (CK-703): up to one and a half times the day's price for what it lacks, down to half for what it has
    plenty of, nothing for what it does not want. The running cost stays at the day's prices. A food that keeps for the trip, so that no unit was packed against its spoiling, counts by the
    part that will be eaten, rounded up, for the rest comes home; otherwise all of it counts (CK-731). Among a
    destination's plans the cheapest running cost wins, then the greater gain, then fewer vehicles, the kinds in the rules' order (on foot
    last) and fewer people; among destinations the greatest gain, then the shorter round trip, then the place id, so the order the
    candidates are listed in does not matter (a test). A trip that does not gain is not made (T4).
  - **The yearly test (T13).** A plan that needs a vehicle the trader lacks is kept only if the year's trips (the fewer of 365 days over its
    round trip and what the pop's year of the wanted goods, at the target's 240-day basis, less what the others at home offer over their own wants (the trader's own spare is off its want already, CK-703), needs over what a trip brings) times the gain of
    one trip pays for the vehicle once (the parts found for it and the build's wages). The
    look then orders the build, which records the trip's destination and amounts (`Build.trip`: a forecast, like a job's plan), and the
    trader looks again at once when the vehicle is built.
  - **Forecasts (T27).** Every job's and expedition's plan counts from the hour its job is made: what it is to take from a place is
    spoken for there (taken out of the stock the next trader's forward exchange sees) and what it is to bring is expected by its trader
    (taken off its deficit); an expedition that has traded counts what it has aboard, a given-up job nothing. Two traders looking in one
    hour therefore see the first one's job.
  - **Saves.** Each pop's last look and pending rest look are saved and checked (the pop exists, the look has happened, the pending look is
    not before it); a build's trip is checked as a plan's destination and amounts are.
  - **The cost of looking.** `economy-soak --looks [--hours N]` opens the shipped scenario as a new game does (below), then steps it hour
    by hour with looks on and reports the looks by trigger, the destinations evaluated, the plans worked and refused, the searches run, the
    time a day's looks take, and the opening (its goods, fleets, first looks and the trips it started part way out) separately.
  - **The opening (part F, CK-434; trade spec section 10 with 11b.6 and 11c.5).** A new game opens with trade under way, made
    procedurally at every start (r134): `open_trade` in the application's setup runs
    `ck_economy_opening::run_opening` after the herds and the people are made and before the first tick. A saved game is never opened again; it
    holds its opening. Every draw is keyed by the seed, the place id, the pop slot and its purpose (`herd_draw`), never a list position.
    The opening's hour is the hour before the first tick, so the engine's own rule that a job started in an hour first moves in the next
    gives a trip that has travelled `k` hours the departure hour `first tick - 1 - k`.
    **The shipped game has looks on.** Starting stock comes from the unified opening rule (CK-588). Structural construction
    leaves non-herd holdings empty, then historical replay, run twice (below), produces and distributes the previous year's goods using the starting
    people, buildings, land, and climate. All goods may open at zero. The scenario has no authored stock tables and no unconditional
    fuel or annual upkeep grants. The rules of that replayed year:
    - **The year is replayed twice (CK-788).** The first time begins with empty stores, so that until its harvest the homes have only the
      day's fresh food. What it leaves of goods begins the second time, with their ages, where they lay: in the homes, in the buildings'
      stores, and in a storehouse's common account and each home's account. Everything else of the first time is thrown away: pay owed,
      opened units, what a hearth or the clothing still gives, manure still drying, the ground dug, and every record. The herds are as the
      opening placed them, both times. The game takes over the second time alone: its make, its spare goods, its records of food eaten and
      paid. The two years have the same people, levels, land and weather. Two is where it stops; a third would differ a little again.
    - **Night soil (CK-875).** The homes make it every evening of both years from what they ate. Each year starts without an unfinished
      load. The loads of the first year pass to the second like all goods, and the second hands its unfinished loads to play.
    - **Last summer's digging (CK-681).** Farms, demesnes, monasteries and nunneries dig clay, stone and ore in the replayed year by the limits of play (§3.16),
      so a bloomery can start with ore although a game starts in October. There is no money in that year: a building's order is its room up to a
      year's target. The days dug come off the digging building's work the same day. What is left of the allowance, and what was dug from each
      place's ground that year, pass on to the game.
    - **A month of local materials (CK-681).** A craft workshop goes on working while another workshop at its place lacks a month (30 days of full work)
      of its main good. What its own store cannot take goes to those workshops. So bloomeries and smithies beside a charcoal pile start with
      charcoal, and smithies beside a bloomery with iron bars.
    - **Materials from other buildings (CK-684).** From the output of the place's other buildings, a craft workshop takes materials for a month of work and
      not for a year; its upkeep, tools, containers and rope still count for a year, and so does ore. A wright that lacks 750 loads of wood for a month's work and 1
      for a year's upkeep takes 751.
    - **Wood and turf nobody has room for** stay stacked at the building that made them (CK-686, §3.15).
    - **Pay (CK-700).** Workers of households without a share in the building get 40% of what a workshop or lumber camp made in the month, as at farms.
      In the shipped start that changes only the fellers' pay: every household that works in a workshop there holds a share of it.
    - **The workers' part of the food (CK-796).** Food is the workers' from the day it is made, 40% of it, and their homes eat from it daily where they work
      (`economy-design.md`, section 3.6). At payday they get what is left of it, and on the last day of the year too. So the game starts with no such part.
    - **Monastery labourers (CK-707).** Just before the replayed year, the empty labourers' places of monasteries and nunneries, and of a noble
      seat beside one, are offered to adults without work in the place's peasant households. A manager's place is not offered. The jobs' aims
      and limits for women and men hold. Those hired leave with their part of the family and join the labourers of their culture and religion,
      or start such a household. Named people do not move, nobody leaves a job for this, and nobody comes from another place.
    - **Jobs of several kinds (CK-818, CK-821).** The order of kinds is that of play (`economy-design.md`, section 3.5). At the start it runs
      in turns:
      - Peasants are kept for the workshops and camps, without a place yet. Labourers come to the places left there, and only then to the
        farms and to the monks' and nuns' own work.
      - Just before the replayed year the kept peasants take their places and become labourers with their families. The places still empty
        are filled in passes: monasteries, nunneries and seats, then camps up to the hands that cut fuel, then workshops, and last the
        rest of the camps. In each building labourers come first, then peasants without work, who become labourers, and then monks and nuns.
      - Every building that hired in this turn then finds its owners again. A storehouse without a keeper asks for one once more.
    - **Managers' places (CK-722).** In the same turn, before the peasants are asked and at every place, every empty manager's place is offered
      once more to grown people without a name and without work who may hold it, in the job's order of kinds. If a demesne then still has empty
      stewards' posts, its labourer household gets that many more workers, who take them.
    - **What a month's pay is reckoned on (CK-689).** The workers' share is taken of what the building made in the month, not of what is left on
      payday. What the building's own work and upkeep used of it is taken off first. What cannot be paid waits for a later payday of that
      year; what is still owed when the game starts is dropped.
    - **Pay with no room (CK-709, CK-661).** Pay that does not fit the worker's home goes on by play's one order (`economy-design.md`, section 3.6): the household's own
      buildings and accounts, its workplaces if it owns none, the religious houses, alms. The building that paid it takes part like the others, as far as it has room. What comes back does not
      count as made, so no new pay is due on it. A craft workshop or lumber camp takes only goods it makes or uses, and what a workshop
      only uses leaves its own products the room of two months, as in play (CK-821). The historical imports are not held to that room.
    - **A building's own make with no room (CK-661)** goes first to the homes' wood on schedule (CK-760), the workshops of the place that lack it and the homes' need of
      fuel, and then to the building's owners and on, as in play.
    - **Food pay to expect (CK-685, CK-717, CK-786).** A household that works for pay starts the game with all the food its work earned in the replayed
      year in its record of food coming in, wherever that food went: what it ate of the workers' part on the days it ate it, the rest on the first of the month of each
      payday. The owners of the buildings that paid have the same in their record of food paid out. Pay that came back (CK-709) is nobody's income. What a household's own
      buildings are forecast to make in a year stands on the days they made food in the replayed year, the first of each month apart from its other days.
    - **Comfort by set-aside (CK-757).** In the replayed year a home burns for comfort only from a set-aside, by play's own rule: what it
      holds beyond a year's need, up to a year's comfort. The set-aside ends with that year and is not handed to the start.
    - **Homes before workshops (CK-760).** A lot of raw wood that a craft workshop of the place can use passes the homes once, whole,
      before its maker stores any of it and before the workshops: a recipe of that year may draw on any maker's store, so what lies
      there must be wood the homes did not need that day. After it a home may still lack no more than its part of the fuel still to
      come: *its year × (O + (N − O) × r) ÷ N*. N is the year of all the homes of the place, from the day the wood's season opened to
      the eve of the next. r is the part of the season's wood still due after that day, by the months' shares. O is the place's fuel
      of other seasons, today turf, at the output the start credits its levels, and never more than N. What a home lacks above that it
      takes of the lot, by CK-757's rounds. The wood itself is read as it comes, never forecast. Nothing of this is saved, and play
      has no such step.
    - **Keeping work in the evening (CK-792).** Butter, cheese, cured fish and salted meat are made at the end of the replayed day, after the
      homes have eaten and the day's make is in the stores, as in play (`economy-design.md`, section 3.9). So the catch and the milk of a day are
      kept on that day. The fresh food the homes left is then no reserve of theirs. All their other reserves hold, and so does the salt that another
      method of the building waits for.
      Both replayed years salt no more than the homes want (CK-835). The start reckons the orders once, after the last hiring, from what the
      buildings are forecast to bring in, and both years and the first day of play go by that number. The replay counts all tools as iron.
    - **Fresh food for the keepers (CK-775).** In the replayed year no recipe has a target for food that keeps under thirty days: no room is made for it and none is reserved in the
      morning. A keeper takes it from its own building's store alone. It makes no more than finds room (CK-822), as in play.
    - **The meal of the replayed year is the same mix (CK-793).** A home eats by its
      diet's shares, takes helpings for a need it falls short of, leaves the rest to the keeper, and then takes second helpings, as in play
      (`economy-design.md`, section 3.9). One reckoning serves both (`crates/economy-consumption/src/food_energy/plate.rs`). In the year before, the plate takes food that keeps
      from the stores too. What a second helping puts aside stays in the home's pantry and is eaten first the next day.
      Both years have the last helping too (CK-832). What the hungry ate on a year's last evening is counted at the first spoilage of the
      year after it, or of play. What they left of an opened unit is in the year's books as thrown away.
    - **Salt from up to three days inland (CK-787).** The places by the sea that boil salt also boil for others near them, and at the start those
      homes have had salt brought.
      - **The start is built twice.** The first build has nothing asked and shows which places boil table salt. Then every other place asks for a
        year of salt for all its people, by its nearness and the middle of the seeded share, split evenly among the salt places it reaches. The reach
        is the longest limit any kind of household has (72 hours out, 144 there and back). The second build has these asks in the salt places'
        orders and is the start of the game. It takes nothing else from the first. The rules for a salt level are the same: food first, only wood
        that is provided, and the order never raised.
      - **Without routes** (the arm of the soak tool without trade) nothing is asked and the start is built once.
      - **Carrying.** Before the start every home may have had table salt brought up to its year, within the same reach whatever its kind. It comes
        from any place that made salt in the year and has some to spare, not only from those that were asked. Less comes from farther away. Homes are
        served in the order of the places, not by distance; when the maker has no more, the next get none.
      - **Everything else is as before:** other goods keep each household's own limit and thirty days' stock, and so does a building's salt.
      - The routes of a new game are begun before the places are built, also when the start is read from a prepared one. A change of routes that
        moves a salt level gives another prepared start.
    - **A month of material (CK-816).** In the replayed year nobody trades, so the crafts would never see the wool, flax and
      hides that lie in the homes. On the first of each month, after payday, each weaving and each tanning method therefore
      fetches what its present hands still lack for 30 days, as far as its building has room. What the building holds, what is
      already opened and what lies free in the other stores of the place counts first. It asks the building's owners first,
      then its other workers, then the other homes, one unit from each in turn. From each group it takes wool, then flax, then
      hemp, or hides, then sheepskins. Before a tanner takes any hide, the homes keep as many as the boats and the repairs of
      the place lack for the month. Each boat's wear is worked out on a copy: in the replayed year no boat wears out.

      The owners give for nothing. Every other home is owed the base price. The building pays with whole pieces of its linen,
      woollen cloth and leather, each to the home it owes most of those that have room. What lies in its store it offers in the
      order linen, woollen cloth, leather. A new piece it offers as soon as it is finished, before it goes into any store.
      What is still due at the second payday after the delivery is settled there, and at the end of the year everything is: in clothing, then in the same material where it still lies free, then in the goods the workers were paid in that
      day, after their wages and before the owners' share. What cannot be paid then lapses. No debt passes into the second
      replay of the year or into play.
    - **Clothing before extra fields (CK-816)** is in `economy-design.md`, section 3.4.
    - `OPENING_STOCKS_RULE_VERSION` went to 13 with these rules; each later change to the opening raises it (28 with CK-779, 29 with CK-777, 30 with CK-794, 31 with CK-792, 32 with CK-787, 33 with CK-802, 34 with CK-818, CK-821 and CK-823, 35 with CK-809, 36 with CK-820, 42 with batch 35, the hunger rules, 44 with batch 37: CK-812, CK-813, CK-816, CK-832, CK-835 and CK-836, 45 with batch 44: CK-872, CK-873 and CK-874, 46 with CK-875, 48 with CK-877, 50 with CK-886, CK-880 and CK-887, 51 with CK-881 and CK-882).
    1. **Historical imports.** With looks on, the opening imports goods demanded by households and buildings from reachable places.
       The replay handoff records each place's gross production and unreserved export surplus, which bound the estimated imports.
       Import quantities also depend on distance, the seeded share, survival in transit and receipt room. Cold coverage and fuel
       comfort are finalized once with the actual first day's degree-hours after imports and before fleets, prices and first looks.
       A start without trade finalizes the replayed holdings directly. Prepared people retain the replay handoff in the cache;
       prepared opening retains the completed game.
    2. **Fleets (r141, r142).** Each noble pop gets a covered wagon if its demesne's horses are above the standard level, else an ox-cart,
       and a simple barge if its place has a landing a barge can use (a boat-only barge party reaches another place from it), else a
       currach if the place is an island (the scenario network gives it an `[[access]]` entry); each monastic pop an ox-cart, or a currach on
       an island. A kind the pop's culture may not build is not given (a monastic pop falls back to the cart). The vehicles are free, built
       (no materials) and include their animals, a living team in full condition (CK-882); no herd loses one.
    3. **The first looks (r135, r141; rule 19).** Every trader looks once, in an order drawn from the seed, by part D's chooser with each
       plan's vehicles either its own and free or new and free, no yearly test. A plan is ranked by the cost of a year of it (its running
       cost for each trip a year plus the price, once, of the vehicles it lacks: their inputs and animal at home prices, no wages), then a
       vehicle of its own before a new one, then rule 13; a vehicle is a candidate only if its inputs are at the place (the trader's own
       stock, what the other pops and buildings offer, and head above the standard level) and its culture may build it. The chosen plan's new
       vehicles are then given, already built.
    4. **Where each trip starts (rule 24).** A job whose goods are all held and whose hands can be had starts at once, its wage paid and its
       cargo loaded, as an expedition `floor(f x H / 1000)` whole hours along its way out of `H` hours, `f` a draw in 0 to 999 (so never at
       its arrival, and a trip of an hour or less at 0); the hours' travel, wear, meals from its supplies and its people's days away are
       done as the unbroken game would have done them (a test runs both). Any other job starts the game gathering.
    5. **Last looks (rule 25).** A trader whose first look made no job gets a last look `k` hours before the start, `k` drawn in 0 to 719, so
       its next look is in the first 30 days; a trader whose first look made a job has its last look at the first tick's hour.
    The nearest producer is found by the exact clipped hours of the way to every producer within the neighbourhood (`Ways::clipped_hours`; a
    way with no crossing wholly within the visiting radius of home takes none, CK-489), asked once for each place and producer, so the opening trims a usual route
    for each producer a place's pops look at that the quick first test (11d.2 rule 3) keeps: a producer's way out whose stored seconds are over
    the cut-off is left out untrimmed (`runtime-m55/ck478-numbers-r5.md`). A first look that makes a job saves
    its last look at the first tick's hour, and the trips it stages are put back from the hour before it. The opening refuses a scenario
    that starts less than a look timer after the calendar's first hour.
- **Homes before salt pans (CK-697).** A *pan* is a level outside the craft workshops whose recipe takes a fuel of the homes: today
  salt boiling, and fish curing. In the replayed year it has no claim on anything that gives heat, neither to burn nor for its
  containers. What its building stores, reserves, protects or asks for among the historical imports is what it would be without the
  pan. The pan burns wood, turf or dried manure and never tallow. It takes them in the morning, from what lies free in the buildings
  of its place, down to the floor of each store. The floor is two figures together. The first is the month's make still kept for the
  pay, and with it what is reserved or planned for others. The second is the heat at which every home's own share of the store covers
  what that home lacks for thirty days, after its hearth and its own store. The floor holds on the morning the pan burns; the pay may
  come up to a month later. Nothing of this is saved, and play has no such rule.
- **Hardwood for the salt barrels (CK-823).** When a lumber camp of the place cuts hardwood in the replayed year, the homes' share on
  schedule (CK-760) and the usual receivers, the workshops among them, come first, and then every home's need for that day. After them
  each building with salt pans is offered whole loads for the barrels of the salt that its hands can still boil that season, less the
  hardwood it holds above its own needs. The homes' later needs come after that. A lot without a schedule serves all the homes' needs
  before the pans. A building gets no more in the whole replay than one season's barrels, even when others have used the wood. It is a
  delivery and not the building's make, so no payday hands it out. Others may use it before the pans boil, and the floor above holds.
- **A season's firewood for the salt pans (CK-836).** What all the homes' needs and the barrels leave of a camp's cut in the replayed year is
  offered to the salt pans of the place for their fires, before the camp's owners get the rest. A building gets at most what its hands burn
  in the year's boiling days, less the spare wood it had when the first such lot came, and no more when some has rotted or been burnt
  elsewhere. If an owner of the camp has no room at home and still lacks fuel, the camp first keeps on its stack what that owner could draw
  by its share. The wood lies in the pan's building and takes room there. No reserve, pay, repair, other work or home counts on it, and no debt
  for material (CK-816) is paid with it. There is one exception: an owner of that building who has nothing else to burn opens what today's
  fire still lacks, up to its share. After the last boiling day of the year what is left is wood like any other. Nothing of this is saved, and
  in play the pans buy their wood.
- **Later:** butchers turn live cattle into more meat than slaughter does, and buildings with room in their herds buy animals (Firm
  direction; out of scope).

