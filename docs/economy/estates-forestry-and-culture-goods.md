# Economy subsystems: nobles and rent, wright's workshop, lumber camp and culture goods

Extracted verbatim from [docs/economy-design.md](../economy-design.md) (§3.25–§3.28) to keep the economy design index compact.

### 3.25 Nobles, the demesne and rent (CK-359, characters P1; owner r188 to r191)

Sources: `small-gaps-r3.md` §3, `rent-r1.md`, `p1-noble-economy-r1.toml`, `p1-nobles-start-r1.toml` (the designer's approved files, kept in
`.pipeline/coordination/history-scratch/`; their hashes are in `assets/scenarios/ireland-768/SOURCES.md`). The contract is the CK-359 spec r3.

- **The noble pop** (`noble`): a pop type like the others, at the peasant birth and death rates, expectations 1000 / 700 / 300, a
  meat-and-dairy diet, and ale, mead, honey and apples for its comforts. Its display name is "nobles" (the glossary). It is the pop that
  characters will belong to; one pop per seat for now.
- **The demesne** (`demesne`): the lord's own land, worked by paid labourers and owned by nobles; the monastery (`monastery`) belongs to the monks. Ten
  labourer positions a level, two land cells a level, 300‰ overhead, the monastery's store capacities. The keys of `owner_workers` are the
  *worker* kinds a building employs and the ratio is the workers one owner covers, so the demesne's is `{ labourer = 10 }`; the new
  optional building field `owner_kind = "noble"` names the pop type that owns. A building without it draws its owners from its worker
  kinds, as before. Owners are hired first, by coverage, from the place's nobles, are unpaid and do not produce; with too few, the
  output takes the existing scaled penalty and the labourers still work and are paid.
- **Rent** (`rent-r1`): living space belongs to its building's owners, so a building whose `owner_kind` is `noble` is **noble-owned**.
  On the 1st, right after the monthly housing fill and before births and deaths, every person housed in a noble-owned building who is
  not of its owner kind pays: the people placed there workers-first (the labourers and their dependents), by the spare step, or by
  overflow. Peasants' own farms, church housing and makeshift shelter stay free.
  - **How much:** for *n* paying people of a pop type *t*, `⌊ n × V_t / 20 ⌋` value units, where `V_t` is the value at the place's local
    prices of one person's necessities for the month: the units the food target gives one person of the type for the month's days
    (its diet profile and the per-good round up to whole units), each at its local price.
  - **In goods, whole units:** a store worth no more than the due is paid whole. Otherwise each good gives its proportional share
    rounded down, then, while what is owed is at least the price of some good with stock left, units of the cheapest such good (ties in
    rules order) are taken, as many as fit in one step. What is left, less than the cheapest unit, is forgiven residue.
  - **Order in one building (building order):** snapshot every tenant's store, value and due; debit every payment in pop order; then
    deliver the debited goods pop by pop through the overhead path into the building's store (what does not fit goes to the building's
    owners by §3.6). Alms the pass itself produces therefore cannot fund a tenant's rent.
  - **Cannot pay:** a pop pays what it can; nothing is carried as a debt. It is flagged short when its store was worth less than the
    due; residue alone does not flag. The flag is saved on the pop, set or cleared at each month's rent, and read by the next month's
    housing fill (§3.8), which houses a short pop last in the spare step. Workers keep their workers-first place.
  - **Counters:** two monthly pop counters, rent paid (what left the tenants) and rent short (due minus paid, residue included), in
    thousandths of a value unit, roll with the others on the 1st. No UI shows them yet.
- **The 768 start:** 34 places with a noble house (`[nobles.<place>]` in the scenario's `economy.toml`): one noble pop of the given culture,
  religion and heads (20, 40 or 80 by the seat's size), and a demesne of one level to 20 nobles. The demesne claims land before the monastery and subsistence farm. The available land limits its opening levels, and the startup report lists any cut. The labourers are added on the levels *left*, and the
  demesne is filled before the other buildings, so that positions elsewhere cannot take the people of a shared pop.
- **The size of the labourer household (CK-704).** Counted are the demesne's places that a labourer may hold, without the manager's.
  - **At a seat with no monastery or nunnery beside it** the household has the fewest workers with which the opening's own hiring leaves none
    of those places empty, and never fewer workers than places. Some jobs need men, so a household can have more workers than places; then
    some women start without work. If the limits on men and women make a place impossible to fill, the start fails with an error that names it.
  - **At a seat that shares its place with one** (Armagh, Clogher, Downpatrick, Ferns and Raphoe) the number is found the same way, with
    that house and its labourers left out. The household joins the house's labourers.
- **Out of scope:** clientship and loans; demesne expansion and noble-owned farms; houses splitting noble pops (characters); seats and
  tags; any rent UI beyond the counters.

### 3.26 Straw, brushwood, hewn timber and the wright's workshop (CK-495; owner r224, r227–r231, r244–r249)

Step 1 of the building condition and upkeep work. Three goods and one building; nothing consumes straw or hewn timber yet (upkeep, winter
fodder), so they are made, stored to their room and the rest overflows by the existing rules.

- **The goods** (`assets/game/economy.toml`): `straw` (a truss of 25 kg, 250 l, base price 3, class `straw`, 100 kg a person), `brushwood`
  (a faggot of 15 kg, 100 l, price 2, classes `wood` and `fuel`, supplying 250 thousandths of `fuel` and none of the `wood` category a
  vehicle's inputs read, 300 kg a person) and `hewn_timber_hard` (a beam of 0.1 m³ solid, 70 kg, price 40, class `timber`, two a person).
  Straw and hewn timber are in a new display category `building materials`; brushwood is in `fuel` with hardwood and peat. `hardwood`
  gains the class `roundwood` (hardwood now, softwood later, never brushwood). Every culture knows all three. A good may now be of a class
  it supplies none of (an authored supply of nothing), and a building may house nobody.
- **Wood for walls goes by weight (CK-825).** Walls count wood in faggots
  (`[building_class_values]`): a faggot of brushwood is one unit and a load of hardwood 3.334, as 50 kg to 15, rounded up. Both upkeep and
  repairs read this value, and so do the plans of what a building keeps. The cheaper good for its worth goes first: brushwood at base
  prices, hardwood where a load costs less than three and a third faggots. Everywhere else, for vehicles, the wright, fires and containers,
  a load counts as before. In the year before the start only whole goods are opened, so a farm that has hardwood alone and needs less than
  a load in that year opens none.
- **Without iron, tools from the place's own ground (CK-778).** Work with iron tools goes at full speed. Without iron it goes at three quarters where the
  place's own ground gives both a stone and a stick, and at half elsewhere.
  - **One answer for the whole place:** some stone can be dug there, and some wood or brushwood grows there. No stock, level, season or right to dig counts. Nothing is taken,
    ordered, stored or paid for, so the brushwood stays for the fires. The bought pair of stone and wood is gone.
  - **Iron or not.** Where the ground gives both, a building compares full work less the cost of the iron with three quarters of the work for nothing, and takes the better.
    Elsewhere it uses the iron it has. On days in June when somebody shears, iron is used first.
  - **Upkeep and repairs** always use iron first. A building's condition recovers by 1 % a month with iron and 1 % a year with simple tools. Walls still take real wood and stone.
  - The wool clip follows the tools too: a farm without iron clips three quarters, or half.
  - As work without iron is worth more in the forecasts, the first wage offers of a game are higher at most farms and religious houses. That was accepted.
  - The year before the start is as it was.
- **Butchers short of tools (CK-783)** cut more slowly and waste nothing: they take fewer animals, and each gives all its meat, hide, tallow and bone. Ten days of one level's work
  give 4 pigs with iron, 3 with stone and wood and 2 with bare hands. An animal half cut waits in hand, over the end of a month too.
- **Straw** is made at 1.5 times the weight of the grain, at the grain's payday, from the **exact** grain yield of that harvest before it
  is rounded to whole bushels: the same staffing, land, suitability, fertility and maturity as the grain, with a carry of its own on each level (saved on the level's record as an exact fraction, which no staffing, pause or resume rounds or rescales: two levels that each yield one bushel of oats make 0.87 of a truss each, not a truss and 0.74 together). A mixed
  harvest adds the exact kilograms of its oats and barley, so 10.4 bushels of oats and 2.6 of barley make (10.4 × 14.5 + 2.6 × 21.8) × 1.5 =
  311.22 kg, 12.4488 trusses: 12 made and 0.4488 carried. No field hands, no grain and no straw. A method says it in data
  (`weight_byproducts = [{ good, from, ratio_pm }]`); CK-519's daily production converts it later.
- **Brushwood** is a fixed by-product of land and shore work (`byproducts = { brushwood = N }` on a method), N a year a level whatever the
  ground or fertility, in the hardwood season (November to February): 3,000 from woodcutting, 270 from the farming methods, 70 of driftwood from
  shore gathering (the farm, the monastery and the demesne; a water method, so its catch follows brushwood's own draw, paid the month after),
  35 from turf cutting; none from herding, the fisheries or the processors. It is a fuel by the accepted fuel rules, the cheapest per unit of fuel
  at base prices (8 for a thousand units, peat 8.57, hardwood 10), and keeps its small reserve through the pops' demand for fuel.
- **The wright's workshop** (`wright`, footprint 100 m² a level, no land, housing or herds): one method, `hewing`, 5 units a level, 4
  `wrights` a level (labourers, then clergy, CK-821; men first, women at most a tenth), 2.5 loads of `hardwood` into 1 beam and 2.5 faggots (the
  chips) for 0.4 work-days a beam: a level of four wrights makes 300 beams and 750 faggots in a month of thirty days from 750 loads, with its upkeep tools stocked beside the loads; one without iron makes three quarters of that, or half where the ground gives no stone or no wood (CK-778). Its
  input is the good `hardwood` until CK-497 gives recipes class inputs, when it takes `roundwood`.
- **Ownership:** the wright is a farm-like kind (owner resolution by employed workers, the pause writer, the saved-owner validator, the
  storage capacity). An authored workshop nobody was hired to at the opening saves an **opening owner**, the place's largest peasant pop (with
  no peasant pop the largest labourer pop, then the largest clergy pop, CK-821; with none it is abandoned), its sole owner while it has no wright; the first hire clears it for
  good, the day its pop has no people clears it too (the workshop is then abandoned and keeps its stock), and a later pop in the slot never
  revives it. A pause before the first hire keeps the opening owner as the one ownership state (no retained owners beside it), so the save loads. The saved building gains the field, so earlier saves are refused by the load identity check.
- **The 768 placement** is ordinary scenario data (`[places.<id>] wright_levels`), written once by the rule: a workshop where the radius
  holds at least four forest cells, of two levels at a settlement of size 3 or more or a size-4 monastery and of one elsewhere (70 places,
  four of them of two levels). The seventieth is Lagore: four cells at its shore, once pasture, are forest since CK-839, a sketch of the alder and
  willow there. At the start a lumber camp stands on them.
- **Decisions and staffing:** the look, the wage offers, the pause and the estate value all value a method's by-products with its output (brushwood at the method's own
  staffing and season, straw from the grain's value), at each reader's own horizon, staffing and price snapshot (the look's upkeep loss takes the shortage factor from the faggots and the straw as from the grain: a tool-short winter shore level is valued below its nominal 17.5 faggots a month); they count only what the place
  wants, as any good. A method that names who makes its goods (`made_by`) names who makes its brushwood too, so a fishery nobody works makes
  none while a farming level beside it does.
- **What moved:** the opening digests, the recorded daily traces of the levels witness (every digest of 731 lines: each level record gains its carries) and of the herd pause witness (609 of 731 lines
  from the wages paid out of the added by-product values), the fixture look trace (47 of 200 lines, only the vectors' length; no look
  decision changed) and the seed-768 economy digests.

### 3.27 The lumber camp: woodcutting moves out of farms (CK-498; owner r261, r262, r278, r279)

- **The building.** `lumber_camp` is universal, with one method, `woodcutting`: today's farm `wood_focus` moved. It is 5 units a level,
  resource `forest` at 4 cells a level from the place's terrain budget, suitability `hardwood`, serving fuel, 12,000 loads of hardwood
  a year (CK-608) in November to February and the brushwood by-product of 3,000 faggots (§3.26). Its job `fellers` has 10 places a level, takes
  labourers and then clergy (CK-821), has activity 4 and CK-456's wood sex row (men by target, women at most a tenth). It has no footprint, housing
  or herds beyond its land claim (the loader accepts a zero footprint for this one building). The farm no longer offers woodcutting, and
  no other building offers a forest fuel method.
- **Owners by owner type.** A camp is placed with an owner type, `peasant`, `noble` or `religious`, saved on the building
  (`BuildingState.owner_type`). Its owners are the place's pops of that type, by their people, as CK-481's storage. With none left, the
  pop with the most fellers employed inherits it; with none employed either it is abandoned and keeps its stock, and hires as usual
  (CK-481's keeper pool does not apply: fellers come by the ordinary hiring). Owner pops' own fellers cost them no wages; a religious
  camp's labourer fellers are paid by the monks. A camp offers at least 40% of the expected profit per worker as pay, like a farm (CK-700).
  The offer is reckoned on wood cut at the place itself. A camp that cuts farther out pays the same wage for less wood, and pauses
  when that wood does not pay it (CK-748).
- **Authored as data.** A place's override gains `lumber_camps = [{ levels, owner_type }]`, at most one per owner type, and `farm_units`,
  the farm's capacity in units, replacing the farm levels times five when present: the farm is written in units because its methods cost
  1, 2 or 5 each, and a remainder below 5 is held exactly. The 768 start moves the woodcutting the accepted opening placed on its farms
  (82 levels at 59 places) into peasant camps of the same levels and lowers each farm to `U - 5L` units, so the peasants' land work is
  unchanged and the moved units are not refilled with food. The list is what each place has at least; camps by need can add to it (CK-735).
- **The opening places camps first.** Before the demesne, the monastery and the farm, each camp level claims four cells of the place's
  owned forest from the shared budget and is credited to the fuel need by the function that credits any picked level: the terrain-adjusted
  estimate of its annual output, 12,000,000 fuel units of hardwood (CK-608). The brushwood is no part of the credit, as no method's by-product ever
  was: crediting it measured, on the shipped start, a turf level fewer at four places (Kildare, Roscrea, Ardagh and Ailech, down to 60%
  of their fuel capacity). A camp that does not fit refuses the load, naming the place and the camp. Opening tools and fuel come from the unified
  historical replay and estimated imports (CK-588). Camps keep their ongoing tool requirements. Household fuel comfort
  and cold coverage are finalized after imports.
- **Camps by need (CK-735).** When the demesne, the monastery and the farm have their levels and one year's fuel is still not covered, the
  start adds levels of woodcutting one at a time, until the need is met or no level can fill its cells. They take the forest that the
  herds left, then free forest beyond the place's land, and are credited by their hardwood at the factor of their distance. They join the
  peasants' camp or make one. A place without peasants gets a camp of its clergy, or else of its nobles. A place without a peasant,
  labourer or cleric of working age gets none (CK-821). The need is always that of one year, never the higher target the start works to when it has land and
  hands to spare.
- **Camps before the buildings pick (CK-777, CK-794).** What the camps by need must cut is known only when the buildings have picked, and a
  building boils salt only from wood that is already provided (CK-697). So where a place may have camps by need and a building of it could
  boil salt, the place is divided twice, each time from the state after its herds are fixed.
  - **First without salt:** the buildings pick, and the camps by need are placed. If there are none, this division is dropped and the place is
    divided once, as any other.
  - **One camp level more, for a pan.** If the year's fuel is met and less is left over than the cheapest salt level takes (its fuel and the
    wood of its containers), one more camp level is sought on the ground the first division left. Never more than one, and none if no whole
    level can be claimed.
  - **Then with salt:** those camp levels are booked first, with their own cells, their free cells and their boats. Then the buildings pick.
    The camps' wood is held beside the needs: only a salt level reads it, every other pick sees the needs as if it were not there. When all
    have picked it is credited.
  - **The second division is the place's result** if its fuel covers the year with what its salt levels burn and, where a level more was
    added, a salt level was really placed. Otherwise the first is, whole, and the ground of the level more is free again.
  - **What can change for others.** Where a level more stands, later places may find other cells or fewer. After a salt level, a later pick at
    the same place may cut free bog, because the held wood is not yet counted.
- **Turf on free bog (CK-735).** Turf on a place's own bog is chosen as before. A turf level that needs a free cell is offered only for
  what the wood in reach cannot give, because a camp costs the farm nothing and a turf level takes land work from food.
- **Islanders cut across the water, each level with its boat (CK-740; owner BJ, BM, BO, BW).** A place offshore at all tides takes
  free forest and bog on other shores, at most 30 km of water away one way (`water_limit_m` in `[outside_ground]`) and 10 km inland
  of the landing. Its own forest or bog needs the boat too where it lies off the island: always when a mainland place stands on the
  same piece of land, else when more of its cells lie off the island than on it.
- **The boat and the distance.** A level takes the class of boat with which it makes most: a currach or a simple barge.
  The hours of ferrying count as distance on land, so a far shore yields less by the same rule as far wood. A boat
  also carries only so much in a year of trips. The level makes the lesser of the two. Both figures are fixed when it is placed.
- **Places by the boat.** A level whose boat carries less than its people could cut has fewer places, as many as keep the boat busy.
  A strong crew cuts no more there than the boat carries. Pay, tools and wear go by those places; the camp's store does not shrink.
- **Fuel hands (BW).** A camp by need calls only so many people from other work as its place's year of fuel takes. Beyond that, up to
  its places, it takes only people of its own place who have no work. This holds at the start and on the 1st, for island and mainland.
  Where the camps stand before the buildings pick, they call people for the larger of two shares of their wood: the fuel the place
  lacks without them, with what its salt burns, and the wood of the containers (CK-777).
- **What becomes of the boat.** The start gives each such level its boat for nothing. While the level stands, paused or not, no one
  else can use the boat. When the level is given up or lost it becomes an ordinary free boat of the building's owners. In play no
  level across the water is founded yet, and a farm's turf level there that switches away does not come back.
- **Boats wear by their kind (CK-741; owner BN).** A kind of vehicle may name its own hours of movement for one wear (`hours` in its
  `wear`); without them the `wear_hours` of `[expedition]` count, 720. A currach uses up one hide for 2,880 hours, 120 days under way, on a
  trading trip and at a camp alike.
- **A camp's boat wears by the work of its level.** Each noon the level adds its staffed days to a saved balance. Only the time on the
  water counts, not loading, landing and rest. On the 1st, before the month's hiring, the building pays each wear that is due from the
  stock its tools may draw on. The payday books it as an outflow of its own.
- **A boat without its hide stays home.** A level that cannot pay is paused on that 1st, and keeps its cells, its boat and what it owes. It
  works again after a 1st on which it paid, if its season and its forecast allow. Nobody stops in the middle of a month.
- **The owners look for it ahead.** In play the yearly targets of a building hold the wear of its levels' boats at full work. The year before
  the start neither uses nor keeps any. When a level is given up nothing is paid, and the boat is freed without wear.
- **One forest budget.** Every camp claims its cells from the place's shared land budget, with or without a herding or recipe method
  in the rules, so two camps of different owner types never occupy the same four cells; a later pick sees what the camps took. Free cells are held
  in one index for all places, so no two places cut the same forest either. Places take theirs in the scenario's order (CK-734).
- **The general forestry rule.** CK-454's forestry rule is no longer named for a method or for hardwood: a level whose method's annual
  output includes a member of the `tools` class meets its tools need from that nominal output of that good first, counted once in
  forecasts, and the withheld amount is taken from the output of the method whose level held it back, each level once. By-products do
  not count. A method whose annual output makes several tools goods is valid: its level draws them one after another in the rules' good
  order, each up to its own nominal output, the need falling by what each good supplies of the tools class, and each good's withheld
  amount is used and valued once in the forecasts and in the month's settlement. The nominal output follows the ordinary production
  of that good: the same season table (oats, barley and peas/beans share the `grain` table, as in production) and, on a method that
  works usable land, the quality of the level's own ground against the reference
  (CK-706), so a tools-class grain is withheld by the amount the level makes
  that month and no more. A level of a material method (clay, stone, ore; none is made since CK-680, §3.16) settles the month a payday closes, as its ordinary production does
  (April on 1 May), so a payday withholds the closing month's share and a forecast keeps its own month; a bog-ore level's nominal
  output carries the claim's carrying factor (CK-524) as its ordinary yield does. A water method's catch is not a forestry output
  (CK-498 r8: the catch is CK-453's seeded draw for each day and has no nominal output before upkeep), so such a level meets its
  tools from stock like any level and its catch is routed whole.
- **Historical CK-498 measurement** (the opening only, no day stepped): no place changes a turf level or its seeded fuel, every place
  keeps 100% of its fuel capacity at full staffing, and every one of the 365 pops has the same opening fuel at matched inputs, read at
  the starting fuel seeder's own boundary (the place's land, the prices it chose by, the pop's people and the fuel it held before
  seeding; paired by place, pop type, culture and religion; Tory's two peasant cohorts included). The annual hardwood estimate at the
  staffing each opening hired is 246,000 loads for the accepted opening's woodcutting levels and for the camps with the women cap and
  without it: the old levels were fully staffed, and so are the camps. Work risk and activity: the
  `woodcutting`/`fellers` row has the wood row `wood_focus` had (men 2 and 4 per thousand, women half), and `wood_focus` has none.
- CK-588 supersedes the terrain fuel grant and its matched-grant parity test. The recorded capacity values remain a historical
  witness and the per-place 95% full-staffing fuel-capacity gate is retained. Opening fuel is now determined by replayed output,
  needs, storage, stacks at the maker (CK-686, §3.15) and imports.
- **Not run.** Year-scale tests are owner-only: the change moves the shipped daily trace, the yearly digest and the soak CSV (woodcutting
  changes building and job), and they are left as they are.

### 3.28 Culture goods: arrival, the saved sample and the last comparison (CK-463; owner r171 to r173)

Each culture's entry for a good (CK-462: `known`, `factor`, `used_year`, `wanted_year`) gains three saved fields, and each culture gains a saved population sample. All of it is canonical state, so a save older than the build is refused by the build-ID check.

- **Arrival.** `arrival` is a year, the prehistoric mark (shown ">0 BC") or none, saved together with its source: *start* (known at the opening), *start by data* (known at the opening with an AD year from `[culture_goods.<id>] arrival = { good = year }`, for example the isles' wine at 450), *introduced*, *adopted by use* or *adopted by event*. One date is kept: introduction sets the year of first contact, and adoption overwrites it (r172). An event on a good already adopted changes neither the date nor the source. The data year is a whole number above 0 for a good the level knows at the start, or the rules are refused naming it.
- **First contact** is one transition, the first of: a positive trial target for a pop of the culture at the day's snapshot, funded or not (read from the same profile rows and exact group targets as the demand, and for a diet profile with class entries (dairy, fish) from the accepted class calculation (`diet_classes::prepare_diet`), once a day before the price step, only for goods with no arrival); any use counted to the culture, functional use included (`add_used`); an event adding use or adopting the good (`introduce`, `add_used`). Every later contact leaves the date alone.
- **The learning sample.** On each 1st the culture's population is counted afresh and saved (people, year, month); the opening takes the first. The new sample replaces the saved one first, and the adoption check (CK-462 section 3.2: `used_year` at least the target `ceil(sample x learn_pm / 1000)` in units, people above 0) then uses it, on 1 January too, before the taste update and the reset. The window reads the saved sample, so it shows the last checked target, not the live population.
- **The last January comparison.** Before the reset, each good compared that January saves its share of the culture's value-weighted use and of its value-weighted want across all its profiles (parts per million, valued at the base price), the year, and what the clamped update did to the factor (rose, fell or unchanged). A good not compared (not adopted before that 1 January, no want that year, or a culture with no use or want) keeps its last comparison, if any, and saves the skipped year; a new comparison clears it.
- **The window's data** reaches the UI as `game.culture(id, revision)` from the same revision cache as `game.place`: the header figures, the saved sample, and for every good its category path (with the rules' category order), tags, base price, taste, use and target, arrival, comparison, skipped year and the places where a pop of the culture has a trial target now.

### 3.29 Irish clientship: free and base clientship (CK-475; owner r185, r198, and Option A reconciliation with CK-519)

The first active contract kinds under CK-470: `free_clientship` (*sóer-chéile*) and `base_clientship` (*dóer-chéile*), authored in `assets/game/economy.toml` and implemented in `clientship.rs` and `contracts.rs` of `crates/economy-contracts/src/`. The saved contracts are in `crates/economy/src/lib/contract_data/`.

- **Kinds and culture gating.** Both kinds apply to `gaelic` peasant clients (inherited through CK-462's culture tree, including `dal_riatan`) contracting with a `noble` or `clergy` lord of any culture within 30 km: 7-year monthly terms (84 periods), `active_limit_groups = { client = "clientship" }` (at most one active clientship per client across both kinds), `new_limits` of one new fief per month per side (`group = "fief"`), lord-only breaking (lord breaks/moves out of range forfeit the fief; client moves out of range close out returning the fief), protection `+150` pm (free) or `+250` pm (base) read by CK-471, and minimum credit `300` pm (free) or `200` pm (base).
- **Fiefs and renders.** On the 1st of each month, peasant pops with `security_pm < wanted_pm` seek free first if the gap is under 150 pm and base first otherwise, nearest eligible lord first. Fiefs are `500` pm (free) or `1,000` pm (base) cattle per client person rounded half up. A lord gives as many head as the least of that size, the live spare above each herd's ordinary standard line and status reserve within the lord's remaining daily CK-470 §4.2 allowance, and the room in the client's own herds; a lord with none to give is passed over (CK-708). The render is priced for the head given. Monthly render bundles are fixed at creation from the client place's moved prices (`beef 30%`, `pork 20%`, `barley 30%`, `cow_milk 20%`, redistributing shares proportionally for any unpriced or absent market good) at `10` pm for both kinds (1% of the fief a month; the base client's was `20` pm until the owner's decision of 2026-12-24, CK-721) with exact `TermCarry`.
- **When a named good is short (CK-718).** Clientships and loans pay each named good in itself first. What is still lacking is made up the same noon in the payer's other food, by value at the payer's prices: the food it holds most of first, never a live animal. The last unit may go past the lacking value; the rest stands ahead and is used in a later month before any more food goes. Where the food does not reach, it goes for whole named units only, and the rest stays in arrears. Only the value left uncovered costs credit. What stands ahead when the contract ends is lost; it is less than one unit of one food.
- **The end of a term (CK-708).** Each kind with a fief says whether it is given back when its full term is served (`fief_returned`).
  - **Free:** it is given back, unless both sides would make the contract again. Then as many head as the client still holds, up to the old fief and the size for its people, stay where they are under a new contract, and count as given back. That asks for a client who would want a lord without this contract, a lord within range, and credit enough after the old contract is settled.
  - **Base:** the client keeps it and owes only unpaid renders.
  - A household whose term ended without a new contract seeks no lord at that noon. When the client's side ends a contract before its term, the whole fief is owed.
  - **The contract window (CK-710)** says under "at the end" what becomes of the fief: "keeps 18 cattle, not owed back" (base) or "18 cattle, less those kept under a new contract" (free). Its "if he fails" line names the whole fief as owed back.
- **Winter hospitality (base only, 1–10 December).** Daily consumption runs in three passes: ordinary household meals first so every client eats before feeding its lord, then hospitality for lords with active base clients, then surplus shedding and per-place ledger reconciliation. Each lord's household burn and nursing are computed once; at-home headcount `H` is split among `c` active base clients in creation order (`⌊H/c⌋ + 1` for the first `H mod c`). Clients supply their shares via CK-458's intake step using only their own CK-470 §4.1–§4.2 food assets — sharing the same day's `PlaceAssetStage` building allowances from the noon contract stage (`run_noon_stage_traced_with_stages` → `run_daily_consumption_at_prices_with_stages`), never touching co-owners' stock or communal storehouse stock. Uncovered calories fall back to the lord's own stores; client credit falls by CK-470's shortfall rule on missed calories valued at the client place's cheapest food per calorie.
- **Harvest labour (base only, August and September; CK-519 Option A).** Per the owner's Option A reconciliation with CK-519 daily production, each base client owes `d = ⌈client people ÷ 10⌉` work-days (`k = ⌈d ÷ 10⌉` workers serving `min(10, d − 10(j − 1))` days) at the lord's owned crop buildings (`method.grows && method.suitability == "crops"`, excluding clergy-only jobs, managers and beekeeping) at the client's place. Workers are hired on 1 August and 1 September at the start of `fill_places_traced` before ordinary hiring, grouping obligations by place so CK-456 §4.5 Pass 1 (called sex) completes across all competing clients and crop buildings (largest building first) before Pass 2 fallback. Harvest labour does not shrink the separate monthly ordinary hiring intake cap, while counting against live job and sex capacities. Shifts are saved in `Employment::labour`, serve mornings `2..=(1 + days)` (counted in daily `today` attendance for crop output, management and upkeep, excluded from `worked_days_millionths` for zero wages, excluded from CK-439 `staffed_job_days`, quits, movement, trade/expedition hand selection and in-building transfers), record served days in `BuildingState::labour_days` (cleared on 1st payday), and release straight to the client's free pool on completion, contract end, or settlement.
- **Opening Ireland-768 contracts.** `assets/scenarios/ireland-768/economy.toml` declares four `[[opening_contracts]]` (`cashel` base clientship, `ailech` free clientship, `clonmacnoise` base clientship, and `armagh` 40-bushel oats loan at 1%/month) replayed from their creation dates to 9 October 768 without moving opening stock, preserving exact `TermCarry`, `periods_paid`, and `next_due`. Every other peasant household that keeps cattle at a place with a lord also starts with a clientship (CK-708): in the lightest grade its culture and credit allow, with the place's first noble or clergy household, made on the first of a month 1 to 83 months before the start, drawn by the seed. A fief at the start is the cattle the household already keeps, up to the grade's size; nothing moves.
- **Not run (CK-513).** Owner-only `methods.year` and `travel.scale` were not run and the six checked-in yearly references were left untouched; the Ireland-768 yearly trace, digest and soak CSV are expected to shift when regenerated because of the four opening contracts, monthly clientship matching, winter hospitality and harvest labour.


