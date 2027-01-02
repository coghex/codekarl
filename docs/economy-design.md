# The first economy slice: design (milestone 9)

**Status: accepted design, 2026-11-08.** The owner signed off r19 as the milestone 9 model ("i sign off"). ck-reviewer-1
approved its engineering (`economy-design-review-r19.md`, ee101993). A fresh viability, feasibility and fun review
(`design-fun-review-r1.md`, by ck-designer-4) was worked through with the owner in r17–r19. The design was written by ck-designer-1
(Class S, `claude-opus-5-5`, high).

- **Implemented:** every slice of §4 except slice 11 is accepted (CK-224 to CK-254, 2026-11-10); slice 11, the Vulkan catch-up, is
  parked. That includes:
  - the follow-up slices 4d, the storehouse fee in step 5 (CK-248); 4e, staffing shared across methods (CK-251); 3b, store capacity
    counting workers in the view (CK-253); and 8b, farmland quality on the yield map (CK-254);
  - the milestone 9 review notes (CK-246, CK-247 and CK-249) and ck-guide's findings: the location panel's monthly counters (CK-250)
    and the view's field room, which charged sea-method levels as land (CK-252);
  - the owner's UI feedback after running the game (2026-11-10, `owner-feedback-ui-r1.md`), slices 12a to 12f: the map-mode bar at the
    bottom centre (CK-255), the UI scale following the window (CK-256), the resizable 1280×800-pixel window (CK-257), the ledger (CK-258),
    pops and buildings as cards or rows (CK-259) and superscript glyphs (CK-260), with their owner records in
    `.pipeline/coordination/m9-design/owner-direction-ui-*.md`, `owner-direction-window-*.md` and `owner-direction-superscript-r1.md`; and a
    test fix for busy machines (CK-261). The UI side is described in `docs/ui-design.md` and the window in `docs/window-design.md`.
- **Later owner decisions** are folded into the sections that they change, with their date and record.
- **Source:** `.pipeline/coordination/m9-design/economy-design-r19.md` (sha256 `69772ff5…`), published unchanged below this header.
- **Revision history:** r1–r19 and their reviews live beside it in `.pipeline/coordination/m9-design/`.
- **Reading the section notes:** the "rN" notes inside the sections record when each rule was settled, and are kept for traceability.
  Where a later revision superseded an earlier rule, the later text is binding.

**Firm (owner, 2026-11-08)** marks the owner's decisions from that session. **Proposal** marks designer detail, **Research** findings
with sources, and **Open** what is still to decide.

## 1. The owner's decisions (Firm, 2026-11-08)

**Pops**
- **Multiple pops from the start,** so that the functionality exists from day one.
- **A pop's identity** is its pop type, culture and religion. Owners and workers of a building are the **same pop**: owners are a count
  inside its employment, and they share the workers' wage. The distinction exists so that entities can own other entities later; at the
  start it will rarely matter.
- **Pop types now:** peasants, labourers, nobles, and clergy.
  - **Clergy** is one pop type for both monks and nuns. The internal pop type ID is `clergy`.
  - **Labourers** are hired at a monastery to work its estate. They earn more than subsistence farmers, through the monastery's
    more profitable output, and so live better.
  - **Clergy** have a low base birth rate. As positions open, monasteries and nunneries recruit from other pops. Clergy have a wage even when
    it is not paid, so there is a demand to hire and a reason for anyone, even a noble, to enter the cloth.
  - **Recruits** are drawn from both of the source pop's pools equally, so the source's dependent share does not change.
- **Dependents** are a share of the population, stored per pop.
  - The base is about 40%: a pop of 100 is 60 workers, and it eats for 100.
  - Dependents are the children, the elderly and the injured or sick. They cannot reproduce and are more susceptible to disease.

**Religion and culture**
- **Allocated by research.** Ireland in 768 is Christian and Irish with **some exceptions,** and representing them is a good test of
  the system.
- **Minority pagan pockets** are wanted.
- **The Norse** arrive later, through an event the owner will design with the event system.

**Buildings**
- **The subsistence farm** is the early peasant building. Its mixed farming method produces several crops together.
  Herding, animal products, coastal subsistence, wood cutting and turf cutting have their own methods (§3.4).
- **Farm** is the planned grain specialist, available from the late medieval era. See the [economy vision](game/economy.md#economy-and-populations).
- **Owner coverage.** Owners must cover the workers, regardless of the building's maximum:
  - one owner per 10 workers on a farm. A farm with 3 owners can have up to 30 workers, and needs a fourth owner to grow past 30;
  - at a monastery, one priest covers 5 monks or 10 labourers;
  - the ratio may differ by building;
  - when coverage falls short, output and efficiency lose a scaled percentage.
- **Monasteries** produce all the goods, including specialty goods (ale, fruit, herbs) in more limited quantities.
  - Some monasteries have no peasants.
  - Others share their land with peasants, who have a subsistence farm there too.
  - Specific monastic production methods can wait.

**Prices, needs and wages**
- **Prices** were first fixed per good at a base price for the first milestone. **Superseded by the owner's later decision below:**
  local prices from buy and sell orders. Markets hold a large stockpile and employ merchants and labourers, but trade does not need
  them.
- **Needs** come in three tiers: necessities, niceties and luxuries ("water, ale and wine").
  - Each good provides different benefits: a hunger value, and contributions to the tiers. Oats satisfy necessities; cattle satisfy
    necessities and niceties; fruit has a low hunger value but a high luxury value and satisfies all three.
  - Each tier is a value from 0 to 100%, with extra negative or positive effects at certain levels.
  - Each pop class has expectations that its satisfaction is checked against. A peasant expects no niceties or luxuries; a labourer
    expects some niceties and no luxuries.
  - Standard of living is affected by these values, among other things.
- **Pops are paid in goods, not coin.** This is how a farm's food reaches its pops.

**Stores**
- **Every good has its own unit;** oats are counted in bushels.
- **Pop stores** are sized by the pop's people, and are where it eats from. They are large enough to last a while. Undersupply or a
  blight can deplete them, which does not kill at once: it slowly drains the needs values, and the death rate starts rising once they
  fall far enough.
- **Building stores** are larger than a pop's on a normal farm. A subsistence farm's can be low, and a monastery's holds a lot more.
- **The flow** (owner r108 to r110, r196, r202 and CR of 2026-12-27; CK-661):
  1. wages go into the pops' stores;
  2. what a building makes goes into its own store;
  3. what it cannot keep belongs to its owners, by their shares. Each owner's part goes to that owner's own
     stores and then by points 4.1 to 4.3. What the owners could not place is then put together and goes
     once by points 4.5 to 4.7, the building that made it left out;
  4. goods that come to a home and do not fit its own stores go on in this order:
     1. to the buildings the home owns: the ordinary ones, split by its shares (a craft workshop or a lumber
        camp only for a good it makes or uses), then its granaries, then its barns;
     2. to its account at each storehouse it owns a share of;
     3. on a voucher, to its account at another storehouse of the place;
     4. only for a home that owns no building: to the buildings it works at;
     5. to the religious buildings of the place;
     6. as alms to the labourers, then to the homes under sixty days of food, the hungriest first;
     7. and only then they are lost, except wood and turf that a building made itself, which stay stacked
        there (CK-686, §3.15).

  Production keeps going; it is capped at what can be held. A building nobody owns gives what it cannot keep
  as alms and then to the storehouse's common stock. A home with nobody left puts nothing on its own account.
- **Surplus wood, turf and manure first cover what the homes need** (owner CB, CK-757). When a building cannot
  keep what it made that day, the homes take it, month by month: first every home up to its need of today,
  then up to the end of this month, then of the next, until that good is made again: wood to the end of
  October, turf to the end of July, manure and what a recipe makes for 365 days. In each round the owners come
  first, by their shares, and then the home that holds the smallest part of its need. The rest goes to the
  owners and on by the flow above. Food is not touched, nor are wages, rent and salvage.
- **In the year before the start the homes' year of fuel comes before the workshops' wood** (owner CD and CF,
  CK-760). Of each day's wood the homes take what keeps them on schedule for their year. Then the camp fills
  its own store, the craft workshops take, what is left goes to the homes by the point above, and the rest
  to the owners by the flow. In play the workshops are not served from this surplus. Some places start with
  fewer tools for it, which the owner accepted (CF).

**Buildings, land and fishing (owner, 2026-11-08, answering review r7)**
- **Fish** is added (with seabirds).
- **Locations have no strict rules on which buildings are built there.** The scenario sets each place up however we want.
- **A farm's maximum size** is set by the usable land in the location's radius. On the islands that is 0. (Owner, 2026-11-09: this caps
  the farming levels; the farm's coastal levels have their own limit, §3.4.)
- **A monastery's size** is limited by its available land in the same way.
- **Island monasteries** have monastery levels but no farm levels. They use a **separate production method for fishing,** which takes up
  less space. When the monastery has more levels than its fields can support, the farming method is forbidden,
  and it supplies only fish and seabirds. **Refined by the owner during review r9, below:** a monastery fishes only when that is truly all it has (it cannot hold
  one farming level, §3.4), and its fishing includes a garden. **Superseded by the owner on 2026-11-09:** a monastery fishes when that
  is the more profitable method, and an island may have coastal farm levels where the scenario authors them (§3.4, §3.13).
- **Clergy:** the pilot recruits clergy from Christian pops. Culture does not matter.
- **Starting stockpiles** are set up at the beginning, and wages are drawn from them until the first production is paid.

**Storage, herds and fishing (owner, 2026-11-08, during review r9)**
- **Goods are stored in real units,** such as bushels, each with a realistic weight and cargo size.
- **Fishing monasteries have a garden** for herbs and vegetables.
- **A monastery switches from farming to fishing only when it is profitable to switch** (owner, 2026-11-09, replacing r9's "only when
  that is truly all it has: no usable land"). Methods are chosen by need and then by empty orders at the start (CK-404), never authored per place, each within its own limit (§3.4).
- **Fishing grounds are not yet designed.** The ocean could provide a resource area with its own fishing radius, and other coastal
  buildings could have other, more profitable coastal methods later.
- **Herds are tracked with the buildings:**
  - a building's herd has a maximum scaled by its levels, and a starting value that is somewhere reasonable;
  - the herd has its own population growth;
  - if pops move, the herd stays with the building;
  - a herd that has lost animals is replenished when there are extra goods to sell, or extra cattle in the stockpile.
- **Live animals and their meat are separate goods.** This lets farms supply cattle to butchers later, and sell cattle to buildings with
  room for more herd.
- **Surplus animals** are butchered automatically, until meat stores are full. Excess meat beyond a full store is destroyed. There is
  no seasonal cull yet.
- **A starving pop** eats its food first. When the food is gone, it butchers its livestock.
- **Dairy** is set by the size of the herd, not by the workers or the size of the building.
- **The herd per level** is based on research, with each head of household (an owner of the subsistence farm) holding the herd. The
  owner approved: 12 cattle, 8 pigs and 7 sheep per level; an opening based on land and a seeded spread; seasonal dairy; and grain recalculated so that a level still
  just feeds its people.

**Methods, markets and barter (owner, 2026-11-08, after review r12)**
- **Every building picks its production method by an estimate of the value of its outputs minus wages.** A building with access to
  several methods splits its levels between them, by what is most valuable:
  - a monastery with sea and land would naturally take one level of fishing, because fish and seabirds have the higher base value;
  - for its second level, land goods are worth more than more fish, which already has a supply. And so on: a natural balance.
- **Sizes are limited only by the available resources:** farming levels by the usable land in the radius, and fishing levels by the fish
  available.
- **Unproductive monasteries** come later. For now, all are assumed productive in some way.
- **Market mechanics come in with the goods.** Price can be as simple as this:
  - demand from the local pops gives buy orders;
  - the supply available gives sell orders;
  - the base price is changed by a value scaled by the difference.
- **Exchange:** local barter now (the designer's recommendation, which the owner agreed). Merchants come in the next milestone.
  **Superseded (owner, r17):** barter is deferred to the merchants milestone.

**Eating, wages, payday and barter (owner, 2026-11-08, answering review r13)**
- **Eating:** a pop eats an equal share of all the food available in its stockpile. (Until CK-793, §3.7.)
- **Zero-hunger goods** (herbs, wool, beeswax) have a **ticking consumption** that benefits the pop's needs while depleting the good.
  **Since (owner, 2026-11-09; light since 2026-12-25, CK-728):** only herbs and light (tallow or beeswax) tick, at a rate per pop type. Woollen cloth, linen and
  leather are worn as clothing (CK-812).
- **Diet shares:**
  - the original diet shares informed the mixed crop harvest. Current outputs for each method are specified in the building data (§3.4);
  - the diet share sets the peasant class's (each class's) demand values;
  - the start-up heuristic uses them.
- **Value after labour and inputs:** a method's output must have the cost of labour subtracted. A farm producing 1 oats yields only 1
  minus what is paid to the workers. Comparing methods compares values after the workers are paid, even as an estimate, because that is
  the true value of the farm. Inputs must be subtracted too.
  - **Inputs** are not yet designed. They are an empty list by design, so that they can be implemented later and their cost is already
    used in the calculations.
- **The overhead share** does not matter much now. It will be defined by building type later; 10% (subsistence farm) and 30% (monastery) are fine for now.
- **The farm's stockpile:** the earlier payday-only exception is superseded by the general surplus rule in §3.6 (owner r108–r110).
- **Barter:** the initiator bears the rounding loss (the designer's recommendation, accepted).
- **Buildings barter only with what is in their storehouse.** Barter happens before any output is registered, so the stockpile always
  shows filled. **Moot since r17,** because barter is deferred.

**Eating and storage limits (owner, 2026-11-08, answering review r14)**
- **Eating is an exact equal share** (until CK-793, §3.7) of what remains, scaled by the pop's stockpile of each good (the designer's option B, chosen by the
  owner). It is not the "most plentiful first" approximation.
- **Storage differs by good:** a pop can store a lot of grain but not much fruit, so it draws on grain more.

**After the fresh review (owner, 2026-11-08)**
- **C1, eating and herds.**
  - Consumption is set by the food a pop holds, not by forecasting. Pops predicting the harvest "would be cool", but it is not a
    requirement. Since CK-786 a home does count on the food that its last year's months promise (§3.7).
  - About 80% of needs supplied is the ideal. In famine it can safely fall to 50%, which slows growth a lot and raises deaths only a
    little. Below 50% the real penalties apply. A surplus pushes towards 100%, which gives the most growth.
  - At the minimum, people eat what is left ("people gotta eat"), and then the needs drop precipitously.
  - **Herd animals are rationed:** there is a breeding floor.
- **Seasons for every good:**
  - the grain harvest is in September;
  - fruit can come from August through November;
  - herds produce in winter as in summer, at a lesser rate;
  - fish may have a season too.
- **C2, owners and alms.**
  - Owners, the monks in the owner pool (the earlier word "priest" was only the owner's shorthand), **collect no wages**. They live
    communally on what the pop and the building hold, and the farms' surplus replenishes it.
  - Buildings only **predict** an owner's wage, so that they can hire.
  - **Excess:** §3.6 gives one order for all goods that do not fit. A building's own surplus belongs to its owners and follows it too (CK-661).
- **C3, positions and movement.**
  - Each building defines how it fills its positions. The monastery has 5 monks and 5 labourers per level.
  - Open monk positions fill as needed, and labourers prefer to become monks when there is room.
  - **Every kind of hiring happens at a rate,** never all at once.
  - Peasants fill open labourer positions slowly, for the better wage. In its employment phase a pop transfers people, averages the
    values at the destination, and takes a share of its goods, rounded down. This is on the hot path.
- **C4, islands:**
  - island houses recruit from nearby populations;
  - the subsistence farm gains a **coastal production method**, so island houses can have peasants;
  - a monastery with truly no peasants draws recruits from nearby places, through the high income of its fishing.
- **Storehouses** (owner idea, adjusted by research; see §2):
  - simple local buildings at farms and monasteries, owned by the pops they serve;
  - depositors are tracked;
  - A home's account is tried after its own buildings, granaries and barns (§3.6). Only a building without owners still gives alms and then to
    the common stock.
  - Public granaries come later.
- **C6:** barter is **deferred** to the merchants milestone.
- **C7, the location panel and map modes.**
  - The place window only selects a place.
  - A **new location panel** fills the left third of the screen, with tabs for the location, its buildings and its pops.
  - **Map modes are a must, as a slice of this milestone:**
    - **stockpile**, stored against the maximum, from red (empty) to green (full);
    - **expected yearly yield**, relative across the map, from red at the minimum to green at the maximum.

    Places are points, so the map is blended. Maps that include consumption come later.

**Storehouse accounts (owner, 2026-11-08, answering review r17)**
- **Labourers' surplus:** the later rule in §3.6 tries their account at any storehouse of the place before it gives the rest away.
- **Movers' accounts:** movers **take their share of their old pop's account with them, as goods**, up to what their new store can
  hold. What does not fit stays with the old pop.

**Starting levels and growth of buildings**
- **A building's starting levels** are set from guesses at how big that building was, not derived from its population.
- **A pop can outgrow its jobs.** Adding a level needs the location to invest in it, which is **construction**: a separate process,
  not yet discussed, and out of scope here.

**Time and growth**
- **The daily tick runs at noon.**
- **Births and deaths are separate rates,** each driven by its own conditions. The design is "complex, but not complicated": it accounts
  for everything available, and stays cheap enough for the hot path. The first slice works these out with the owner.

## 2. Research (2026-11-08)

- **Religion in 768.**
  - Public worship of the old gods by high-status people had probably ended by the mid-to-late 500s. Marginal non-Christian practice
    seems to have continued until about the turn of the eighth century, when druids disappear from the law texts.
  - The penitentials, and the Church's hostility to the *fían* bands (*díberga*, "marauders"), record what it saw as pagan survivals.
  - No source locates remnant paganism in 768, so the pockets in §3.2 are a **marked invention.**
- **The English at Mayo.** Maigh Eo ("Mayo of the Saxons"), our location `mayo`, was founded about 668 by Colmán, formerly of Lindisfarne,
  for English monks. Over a hundred monks lived there by 700, and it went on attracting English students. Colmán's Irish monks stayed on
  Inishbofin (`inishbofin`). Rath Melsigi (Carlow) and Tullylease (Cork) also had English monks; neither is among the 94 places.
- **The Cruthin.** A people of the north-east (Dál nAraidi in Antrim, Uí Echach Cobo in Down), distinguished from the Ulaid in early
  sources although inside the Ulaid kingdom. The annals stop using the name around 773. Our `connor` and `antrim` lie in their country.
  Whether the difference was ethnic or only political is disputed.
- **Population.** A 2019 Queen's University Belfast radiocarbon study (Hannah and McLaughlin) puts early medieval Ireland at several
  million, perhaps over three million at a late-7th-century peak, and already declining by 800. The 94 places hold only part of that
  until villages and the countryside exist (map-design §5.5).
- **Diet and produce.**
  - Hulled barley and oats were the staple crops, with wheat secondary. Oats were eaten as porridge, and barley as bread and ale.
  - Cereals dominated winter and spring. Dairy, the "white meats", dominated from May on.
  - Cattle were the measure of wealth, valued for dairy more than for meat.
- **Hops.** No source puts hops in Irish brewing in 768. English evidence begins in the 9th–10th century, and the firm Irish evidence is
  16th-century imports from Flanders. Monastic ale is plain, or flavoured with herbs.
- **Storage (r17).**
  - Grain was dried in **corn-drying kilns** before it would keep over winter in the damp climate, and stored at each farmstead, often
    in **souterrains** (underground passages) beside ringforts. At Ballyvass (Kildare), a kiln was built into a souterrain.
  - Lords and churches held more, filled by clients' **food-renders**.
  - Communal granaries with deposits are not attested for 768.
  - Sources: TII (Doyle, Long), M28 kiln excavations, Charles-Edwards, *Early Irish and Welsh Kinship*.
- **Demography (general, not Ireland-specific).** Pre-industrial populations with high birth and death rates had roughly 35–40% children,
  which supports the owner's 40% base.

The sources are listed at the end. Kelly's *Early Irish Farming* and Lucas's work are the scholarly references to check next.

## 3. The model (Proposal unless marked Firm)

### 3.1 Goods, units and prices

Each good is a row in `assets/game/economy.toml`:
- its unit (Firm: each good has its own);
- its **base price**, in a notional value unit since there is no coin. It anchors the local price (§3.16; r13 replaces "fixed for M9");
- its **hunger** value, in person-days per unit;
- its **tier values** for necessities, niceties and luxuries;
- its stores.

The numbers are placeholders for tuning.

| Good | Unit | Hunger | Necessities | Niceties | Luxuries | From |
|---|---|---|---|---|---|---|
| hardwood, peat | load | – | | | | farm wood focus or turf cutting |
| oats | bushel | high | ✓ | | | farm, monastery |
| barley | bushel | high | ✓ | | | farm, monastery |
| oatmeal, barley flour | bag | none yet | | | | hand milling, to order (CK-877); homes do not eat it yet |
| husks | sack | none | | | | left by hand milling (CK-877) |
| cattle, pigs, sheep, horses (live) | head | – | | | | the herds (§3.14); horses are not eaten |
| beef, pork, mutton | pound (salted) | medium | ✓ | ✓ | | the herds' slaughtered surplus (§3.14) |
| dairy (butter, cheese) | pound | medium | ✓ | ✓ | | the cattle herd, by season (§3.14; Research: the main value of cattle; butter keeps) |
| peas and beans | bushel | medium | ✓ | | | farm (small) |
| vegetables (onions, leeks, cabbage) | bushel | low | ✓ | a little | | farm (small) |
| ale | gallon | low | | ✓ | | monastery |
| honey | pound | low | | ✓ | ✓ | monastery |
| mead | gallon | low | | ✓ | ✓ | monastery |
| apples | bushel | low | ✓ | ✓ | ✓ (high) | monastery |
| herbs | pound | none | | ✓ | ✓ | monastery |
| wine | gallon | low | | ✓ | ✓ (high) | none in Ireland: defined, waiting for trade |
| fish | pound (dried or salted) | low | ✓ | a little | | monastery, fishing method (Firm) |
| (garden) vegetables, herbs | as above | | | | | the fishing method's garden (Firm) |
| seabirds | bird | low | ✓ | a little | | monastery, fishing method (Firm) |
| beeswax | pound | `light` | | ✓ (small) | | monastery: burned as light (§3.7 step 6) |
| soap | pound | `washing` | | ✓ (small) | | boiling house: boiled from tallow for clergy and noble washing (CK-820) |
| wool, hides, sheepskins | pound, hide, skin | none | | | | herds: worked by weavers and tanners (CK-812) |
| flax, hemp | pound of fibre | none | | | | mixed farm: 57 lb and 3 lb per level per year; nunnery farm: 300 lb of flax (CK-812) |
| woollen cloth, linen, leather | pound | none | | | | weaving and tanning: worn as clothing (CK-812) |

Wheat waits (vision: too dear for ordinary pops). Hops are left out (§2).

**Tags (Firm, owner 2026-11-13; CK-294).** A good's row may carry `tags`, for example `tags=["food"]`: category keys that the UI
groups goods by. The owner asked for them for the market's filter: "the market filter we will have to categorize the goods into
categories, for now just use a checkbox for 'food' and one for 'clothing', goods that we tag with those values we can filter here",
then "you can add a tag for 'herd' too for the cattle, pigs, and sheep herbs and beeswax will remain untagged"
(`.pipeline/coordination/ui-polish-design/owner-direction-lists-designer4-r3.md` and `-r4.md`).

- **The key rule:** `tags` is optional, and a good without it has none.
  - A tag starts with a lower-case letter and goes on with lower-case letters, digits and `_`, at most 24 characters in all.
  - A good may not list the same tag twice.
  - A file that breaks either rule is refused, naming `goods.<id>.tags` and the tag.
  - The vocabulary is open: there is no list of allowed tags, and a new tag needs no code.
- **The shipped tags:**

  | Tag | Goods |
  |---|---|
  | `food` | oats, barley, peas and beans, vegetables, apples, dairy, beef, pork, mutton, fish, seabirds, ale, mead, wine, honey |
  | `clothing` | linen, woollen cloth, leather (CK-812) |
  | `fabric` | hides, linen, hemp |
  | `herd` | cattle, pigs, sheep, horses |
  | `light` | tallow (also `fuel`), beeswax (CK-728) |
  | `washing` | soap (CK-820) |
  | `handle` | hardwood (20 handles a load), bone (2 lb a handle) (CK-802) |
  | `fertilizer` | manure (also `fuel`) and night soil, of equal worth by the unit (CK-875) |
  | none | herbs, wool, sheepskins, flax |

  A test (`crates/economy/src/lib/tests/shipped_data.rs`, `shipped_goods_have_the_owner_approved_tags`) holds the shipped file to this table.
- **Categories:** a good belongs to every category named in its tags. Its optional `supplies` table gives the amount supplied per unit in thousandths; the default is 1,000. A supply must be positive and name one of the good's tags. One hide supplies 8 fabric, and a pound of linen or hemp supplies 1. A whole category need rounds the required good units up; the cheapest full substitute at local prices wins, with ties in goods order. A stock-limited query considers only goods able to fill the whole need. Jobs will define partial and mixed collection separately. No economy system uses the category query yet.
- **Presentation:** A good's tags are kept in the order written and copied into the place view, where each
  entry of `prices` has them (§3.11). The market filter reads them (`docs/ui-design.md` §3.14).
- **Saves:** `economy.toml` is part of `rules_hash` (§6.1), so adding the tags changed that hash. A quicksave made before CK-294
  is refused when loaded, as any save made under other rules is.

### 3.2 Religions and cultures (data, with the start allocation)

- **Religions:**
  - Christianity;
  - Irish paganism, held at the start by a few small **pagan pockets**: peasant pops in remote places (bog and mountain catchments in the
    west), marked as invention in the guesswork log;
  - Norse paganism and Anglo-Saxon paganism, defined with no holders until events bring them.
- **Cultures:**
  - an Irish culture group with regional cultures: Ulaid, Cruthin, the Northern Uí Néill, Airgíalla, Mide and Brega, Laigin, Mumu and
    Connachta. Each place takes the culture of its region, with mixed places where the sources support it;
  - **English** (Anglo-Saxon, Christian), present at the start only at Mayo.
- **The day-one tests:**
  - Mayo has English monks beside Irish pops;
  - the north-east has Cruthin and Ulaid;
  - the pagan pockets share a subsistence farm with Christian peasants at the same place.

### 3.3 Pops

| Field | Meaning |
|---|---|
| type, culture, religion | the identity (Firm). Two pops at a place merge only when all three match |
| `workers`, `dependents` | **authoritative integer head counts** (Proposal, owner: no objection; review r7 Q3). `size = workers + dependents`, and the whole `size` eats |
| dependent share | **derived**, `dependents × 1000 / size` ‰, never stored. It is the owner's "% dependents" (Firm, a share of the population) |
| `needs_pm`, `niceties_pm`, `luxuries_pm` | the three tiers, 0–1000‰ (Firm 0–100%), stored and slow-moving (§3.7) |
| `satisfaction` | stored, default 0, drifting towards a baseline (vision, Firm) |
| `literacy_pm` | stored, shown. Nothing changes it in M9 |
| `store` | goods by good, in each good's unit (Firm). Capacity in §3.6 |
| `pantry_hunger[g]` | per food good: hunger already taken out of opened units of `g` and not yet eaten, in hundredths of a person-day (§3.7, r15) |
| `pantry_needs`, `pantry_niceties`, `pantry_luxuries` | the three tier balances, in hundredths of a person-day (§3.7) |
| `employment` | per building: `(owners, workers)` from this pop (§3.5) |
| carries | the remainders of §6 |

**The pop types:**

| Type | Dependent base | Births | Expectations (necessities / niceties / luxuries) |
|---|---|---|---|
| peasant | 400‰ (Firm, about 40%) | yes | 100% / 0% / 0% (Firm: no niceties or luxuries expected) |
| labourer | 400‰ | yes | 100% / some, about 30% / 0% (Firm: some niceties, no luxuries) |
| clergy | low, about 100–150‰ (the old and sick only) | rare | 100% / some / a little (Proposal) |

### 3.4 Buildings

**No fixed building rules per kind (Firm).** The scenario sets each place up however we want. A place may have a subsistence farm, a
monastery, both, or neither. The kind-and-size tables of §3.12–3.13 are authoring defaults only.

**The subsistence farm** (simulation ID `farm`). This is the building worked by peasants in the pilot.
- **At most one per place** in the pilot. Its levels represent the subsistence farms worked by local peasants.
- **Mixed farming** produces oats, barley, peas and beans, vegetables, flax and hemp. Each level has an output schedule.
- **Coastal subsistence** produces fish and seabirds. It requires nearby sea and uses building footprint (§3.23).
- **Wood and turf** use forest and bog cells respectively. A level of wood focus requires four forest cells and has an annual output of
  12,000 loads of hardwood. A level of turf cutting requires two bog cells and has an annual output of 16,000 loads of peat (CK-608).
  A level takes the place's own cells first. Where they do not suffice it takes the nearest unowned forest or bog, up to 10 km beyond the
  edge of the place's land and on the same piece of land (CK-734). The farther a cell, the less the level makes: a cell 2 km out counts
  for 833 thousandths, one 5 km out for 666, one 10 km out for half. Workers, places and wages stay those of a whole level. No two levels
  hold the same cell. A place offshore at all tides cuts across the water by boat (CK-740, §3.27). A place offshore at high tide
  only is reached on foot and counts as mainland.
  The limits and distances are in `[outside_ground]` of `assets/game/economy.toml`.
- **Livestock** have separate methods for cattle herding, sheep herding and pig keeping. Milking, shearing and butchering supply animal products.
- **Ownership:** owned by its workers, who keep all of its output (`docs/game/crown-military-church.md`). Its owners and workers are the
  peasant pops working it. Several peasant pops of different cultures and religions can work one farm (vision, Firm).

**The monastery** (simulation ID `monastery`). Its footprint includes the church, cells, workshops and enclosure.
- **Work:** monks and hired labourers staff the jobs provided by its production methods.
- **Monastic farming** supplies crops, apples, vegetables, herbs, honey, beeswax, ale and mead.
- **Monastic fishing** supplies fish, seabirds, vegetables and herbs. It requires nearby sea (§3.23).
- **Livestock:** the monastery can herd cattle and sheep, keep pigs, and assign work to butchering, milking and shearing.

**Maximum sizes from land (Firm).**
- A building's maximum levels are derived at load from its place's catchment, as land counts are (r5's adapter, hashed through the build
  id, never saved):
  - **subsistence farm, farming:** `max = free usable cells / 2`, floored. **Since slice 9, "usable cells" are fertility sums in
    cell-equivalents (§3.24).** Its coastal levels share the sea budget with the monastery's
    fishing (below). The farm's size is the sum of the two (owner, 2026-11-09);
  - **monastery, farming:** `max = usable cells / 2`, floored. Farming levels of the monastery and the farm together cannot exceed the
    land;
  - **fishing, monastery and the farm's coastal method together:** `max = sea cells in the catchment / 4`, floored, shared by both
    buildings (r17) (Proposal: 4 sea cells per level; "less space", Firm). This
    is a stand-in until fishing grounds exist: a sea resource area with its own fishing radius (Open). **Replaced in slice 9 (§3.23,
    owner 2026-11-09):** fishing is limited by building footprint, not fish, and needs at least one sea cell in the catchment.
- **The land order.** At each location, the noble demesne chooses its opening methods first, the monastery second and the peasant subsistence farm last.
  Each choice uses the available land and the local demand still unmet after earlier choices. The same order applies when there is enough land for all three.
- **Choosing methods per level (CK-404, by need; replaces the value estimate of r13/r14).** At the start, each building assigns its
  authored levels **one at a time**, and a level takes a method by what the place's people need and order, not by a value estimate.
  Projected prices no longer choose a level's method; starting prices, stocks, herds and wage histories are worked as before from the
  levels chosen.
  - **Needs and orders.** The people counted are the place's authored pops, before a noble seat's nobles and labourer household are
    added (those are sized afterwards, from the demesne levels that survived). A place has two needs for a year: **food** (each
    person's hunger for 365 days, in hundredths of a person-day) and **fuel** (each person's fuel need for 365 days, in thousandths
    of a fuel unit, from the pop type's `fuel_need_milli_day`; nothing until data names one, and a need of nothing is met). It also
    has a **yearly order for every good** its people want: a food's order is the yearly diet projection, a comfort's is the live
    market's tier rule for 365 days instead of 240, each pop orders the larger of its food and comfort amounts for a good, and the
    place's order is the sum of its pops'.
  - **What a level provides (CK-660).** One count of what has been provided is kept for the place and carries from building to building.
    Each fuel good counts towards fuel by what a unit supplies, and each good towards its own order. Towards food a level gives calories
    and the six nutrients of the meal (vitamin C, vitamin A, iron, iodine, vitamin D and calcium), and each year of sun gives its vitamin
    D by the place's latitude. What the kept herds give, and what they displace,
    is counted in the same way (CK-779). Only the trials that fix the herds count it whole: the copy that keeps them (next point) and
    the dairy herds' test (CK-715). **Fresh food** (it keeps under 30 days and a diet entry
    holds it) is counted in the month it arrives and only as far as the place's people eat it: up to what their diets give its entry
    that month, with its nutrients in the same proportion. Each fresh good has one entry, the one that names it or else the first class
    by id. **Every other food** is counted by the good up to the people's store of it: the place's people times the good's
    `pop_limit_milli`, once for each year worked to.
  - **The herds and shearers are fixed first (CK-660).** The place is placed once on a copy by the rule of CK-404 (for every need the
    method with the fewest units, everything counted whole, the shearers after all the picks). Of that copy only each building's herding
    levels are kept, with their ground and the butchering and milking placed with them, and its shearing level if it has one. They are
    placed first, building by building, and herding is no choice after that. A butchering level is placed beside a herd level only if
    the building then makes more of a good that butchering makes (CK-704). From here on the herds' milk and meat count by the month (CK-779).
    A building with sheep and no kept shearer still gets one
    after the division if a unit is free or a one-unit food level can be given up.
  - **Each method serves one need** (`serves`, `food` by default or `fuel`) and can be chosen only for that need. A fuel method is
    never chosen for what else it makes.
  - **A level takes the first of these that gives a method:** (1) the **unmet need**, the less covered of the two first (shares
    compared exactly, food by its counted calories, food when equal). For **food** it is the method whose level adds most for each of
    its workers: the calories it adds and the mean of the six nutrients it adds, each as a share of a year's need, after everything the
    level displaces is taken away, divided by the job places of the level and of the levels placed with it. On a tie the method with
    fewer units in this building goes first, then the earlier one. A building counts a nutrient only up to its part
    (below). The food step ends when the calories reach the building's part, or the whole need once it works for the whole place,
    even if a nutrient is short. **Room for a larger level:** when the pick would shut out a larger food
    candidate that fits now, the best such one by the same rule is tried against it on copies: the larger level with the levels placed
    with it, or the pick and what the rule picks after it in the same units without the larger level's method. The larger one is taken if
    it adds at least as much in all. For **fuel** it is the method with the fewest units in this building so
    far, earlier in method order when equal; (2) the **empty orders**: among the food methods with room, the one that fills most of the
    still-empty orders, valued at base prices, a method that fills nothing not taken, equal ones in method order; (3) **one more year**:
    the place's needs, nutrients and orders are each raised by a year's amount, with a year of sun, and steps 1 and 2 tried once more (a
    raise that places a level stays for the place, a raise that ends in a cut is undone). What people eat fresh in a month is not
    raised, nor are the orders of fresh food (the trials that fix the herds do raise the orders of the herds' milk and meat,
    CK-779); food that keeps has one more store; (4) the **fallback**: the first food method with room; (5) **cut**:
    the level is cut and reported, and so are the rest of the building's levels.
  - **Each building does its own part first (CK-669).** When a food building's turn begins, its share is its units left free after the
    kept levels, out of those of the food buildings not yet done. Its part of the place's calories, of each order and of each nutrient is
    what the place has of it then plus that share of what is lacking. The building works to its part of the calories and then of the
    orders; it also comes to its orders when no food level it can place adds anything. When its part gives no level it works for the
    place's whole need and whole orders, and only then comes the year more of (3). The part only says when to stop: what a level
    adds is still measured by the place's whole need. The last food building's part is the whole.
  - **Where people are still hungry (CK-701).** Above, fresh food counts only up to what the diets give it in a month. Hungry people eat
    more of it than that. So a building chooses by what hungry people eat when three things hold: its own part of the calories is not met,
    no field with room adds anything by the count above, and what the place's people would eat in a year is less than the building's part
    of one year. Then the fresh food past its usual count is counted too, in each month up to that month's part of the year's hunger and
    never past the month's need. Fuel keeps its turn: if it is the less covered need, it goes first. The extra food is counted for this choice only.
  - **Levels that keep fresh food (CK-775, CK-780).** A level whose work turns fresh food into food that keeps may be chosen for food: a
    curer where the building has a fishery, and a dairy or a salter where its herds leave milk or meat over.
    - **What it can make** is reckoned from the standing levels, month by month of the replayed year. It works only on what is left in its own
      building's store: the make that finds room there, less the whole share of all the people who may draw on that store, less what the hungry
      eat. That is the careful side: fish that two farms leave between them may count at neither.
    - **What it needs** must be there too: hands, wood to spare for its fire and barrels, and salt made at the place, of which the homes' tables
      take theirs first. So only places by the sea have such levels, and none inland.
    - **What is tried:** the keeper alone where the place has salt to spare, otherwise with a salt pan, and a new fishery with either. Where no butcher
      stands, butcher, salter and pan are one try. The levels of a try are placed together or not at all. They are picked in the food step
      only, and only if the place's food gains by them.
    - Buttermilk counts once, for the building that churned. The trials that fix the herds know no such level.
  - **The order:** places in file order; within a place, the hands of the standing camps, the kept levels, then the demesne, the monastery and the subsistence farm; levels one
    at a time.
- **Places by the sea boil salt for their tables (CK-697).** The start's yearly orders hold a year of table salt for each household:
  1/40 lb a person a day (CK-696), rounded up for the household. A food building at a place with sea may be given a level whose
  recipes burn fuel and take no other input: today salt boiling. What a level makes, burns and fills is worked out from its recipe at
  full supply over its season: 6,120 lb of salt, about 389 units of fuel and 3.06 containers.
  Together with a curer, dairy or salter it comes in the food step (above). By itself it is only ever chosen in step 2, the empty orders, by its
  value like any other, and only when all of this holds:
  the building works for the whole place, or the place's food, counted with one year's stores, covers its year; the levels already
  placed provide the fuel need with this level's fuel and the wood of its containers added; and they provide enough container goods
  for this salt level and those before it. The wood of camps by need that stand before the pick
  counts (CK-777); wood that a camp could still cut does not, and turf is no container. Once
  placed, its fuel and container wood are added to the place's fuel need. Its salt fills the order and is no food. The trial that
  fixes the herds and shearers knows no salt level, and the year more of step 3 does not raise the salt order.
  In play the order for salt is what it was.
- **People for the levels (CK-815).** A place counts its adults by kind before anything is placed, and each level takes its people from
  them. A level that nobody would work is not placed, and a level with part of its people counts for that part of its yield. Herds have
  their people first, then shearers, then the other work. Standing camps have theirs before the buildings pick: peasants first, who become
  labourers for it, then labourers, then clergy. A place short of people starts with fewer levels, and the report of the start says "no
  eligible hands".
- **Clothing before extra fields (CK-816).** At the start of a game a place gives its units to work in this order:

  1. The horses, the herds and the people who go with them, as before.
  2. Ordinary picks, building by building, until the place has one year's food and one year's heat. A building that could
     only go on by working for a second year, or by taking any food at all, waits.
  3. Food up to a margin: `opening_food_before_clothing_pm` in `economy.toml`, 1250 thousandths of the year's need. No
     second year is begun for it.
  4. Salt pans, for as much of the year's salt order as is still empty, where fuel and containers are to spare.
  5. Weavers and tanners, one level at a time, in whichever building adds most wear, until the place has a year's wear or
     nobody can add any.
  6. The rest as before, each building with the share it had. A new field or herd can give a craft more to work with, and
     the wardrobe is looked at again after every level. Where the place is clothed, a craft still goes in for sale if its
     goods are worth more than the orders that the next level would fill.

  No level goes in from step 3 on that would take the place below its margin of food or its year of heat. The wood of the
  camps counts, whether they stand already or come afterwards. If a place cannot reach the margin, has no material for
  cloth or leather, or falls short once its shearers and camps are settled, it is divided as it was before this rule.

  A year's wear is what the place's people use in 365 days: an adult 1 person-day a day, a child 0.6, an infant 0.3. What a
  building could weave or tan is reckoned from its own fields, its own butchers and its own shearers, with the people who
  are really there for them. The reckoning only chooses work. It puts nothing into any store.
- **The result (CK-406)** keeps each producing level in placement order, with its method, ground and completed paydays on that method.
  The method counts, the suitability sums (each level's own suitability for each good on its own ground, added up) and the grazing
  sums (each level's ground, added up) are kept equal to those records: they are saved with the building, and a load refuses a save
  where they differ (below). The field room a building uses is that of its usable-land levels, each on its own terrain. Storehouse
  levels are storage kinds, not producing levels and have no records. Usable-land methods keep their chosen terrain (including forest and bog); wood and turf keep forest and bog
  respectively; sea methods have no ground. Levels cut at the start have no record. Herds count every non-sea level (§3.14).
- **Paydays:** every level starts mature at 13 completed paydays. A payday uses `min(completed + 1, 13)`, then stores that count;
  seasonal output uses `(count − 1) / 12`. Herd products follow the herd and do not use this fraction. CK-406 introduced these accounts. The switching rule follows below.
- **Unpaid work (CK-408).** each level keeps an account in 144,000ths of a unit
  for each seasonal good its method pays, excluding goods supplied by its building's herd. Each payday adds that month's work at
  the yield and staffing used that day and subtracts the exact seasonal output before the building's carry; the account rounds down
  and cannot become negative. Mature starting levels open with twelve months of this calculation. Both save-load paths require
  exactly the accounts the method needs, with nonnegative balances of any size.
- **Choosing a method (CK-451, CK-483).** On its decision day the building compares the value of staying with the value of each
  eligible change over the next twelve paydays under those alternatives. It values goods up to the place's remaining demand, and food
  also past it where people are hungry (below). A switch must cover unpaid work, the new method's slow start, any herd costs and the margin.
  The building saves the move with the largest positive surplus. If none passes, it keeps its current method.
- **The margin rests on the work given up (CK-784).** It is 200‰ (`method_switch_margin_pm`) of what the building would lose in the coming year if
  it stopped that work and left the space empty: the levels' own goods, and what the rest of the building makes less without them. So herds,
  butchers, milkers and shearers have a margin too. It is the same whatever takes their place, and a move into free space has none.
- **A chain of work is judged as one (CK-776).** Work that lacks an input is tried together with the work that makes it, such as cheese with a
  salt pan and turf for the pan: at most three kinds of work in a set, and at most twelve sets for one start. The set is one move. On the 1st all
  its levels are placed, or none.
  - **What other work uses is a want.** The yearly inputs of the other buildings' standing work count as wanted, if that work could run. The building's own
    inputs count as far as its forecast uses them. What lies open in a store counts as held.
  - **What others can spare** counts in the forecast, month by month: what the place's other buildings make beyond the homes' orders and their own work.
    A boiler of bones burns only home fuel of its own building, and soap makes no want for tallow.
  - **Fresh food counts in the month it comes,** as far as people eat it then. Milk and fresh meat keep their yearly orders.
  - **No move leaves the place less food** that its people can eat in a year, whatever it earns. And a move must make more of something that its new
    work makes; only taking up a herd is not asked this.
- **More food where people are hungry (CK-781).** Food past the orders is worth its price as far as hungry people can eat it: fresh food in its month, food that
  keeps as far as they may hold it, never past the year's need. What the building's other work would give without the change is eaten first, by a forecast year of its
  own. If a change uses up food that would have been eaten, that comes off again.
- **Butchers count the whole carcass (CK-783).** Meat, hide, tallow and bone that a butcher cuts count at their price up to what is cut or what is ordered,
  whichever is more, in the look and when a building thinks of giving up a level.
- **What homes lack in their food** changes what makers expect to sell: a home short of a nutrient is reckoned to buy the food that mends it first
  (CK-799, `economy/markets-storage-and-diets.md`).
- **What the building knows.** The forecast uses the building's staffing, levels, stock, herds and work in hand on the decision
  day, after the day's exchange and consumption. It values goods at the place's saved opening prices for that month. In a
  partial first month it uses the starting prices. Wage offers are those in force. A price change since the start of the
  month therefore does not reprice the forecast.
- **Staffing per method (exact):** there is no integer `staffed_m`. Let `weighted_g` be the sum, over the method's levels, of each
  level's own suitability for the good times its payday count less one, and on usable land times the quality of its own ground (§3.24,
  CK-706). Each month's output is the quotient of `annual_g × weighted_g × season_pm_g[month] × staffed × cov + carry_g` over
  `12 × levels × workers_per_level × 10⁹ × reference`, with the reference 550 on usable land and 1 otherwise.
  The remainder is the exact carry, held and saved in `u128`; its unit is twelve times finer than before CK-406, so it can pass 64
  bits. The product is worked in 128 bits when it fits and exactly in arbitrary size when it does not (a legal payday of the old units
  may), so no payday is refused that the old units paid. A zero-position building has no denominator and a zero or absent carry.
  Mature levels preserve the old output exactly, day for day.
- **Saved levels (CK-406):** a save holds every producing building's records and its carries. A level that holds free cells saves its
  claim, its own cells and the free ones; a load refuses a claim whose cells are not free ground in the place's reach, are held twice, or
  do not add up to the level's cells, and refuses own cells past the land budget they share with fields and herds (CK-734). Both ways of loading a save (a start
  from it and a load during play) check them before installing anything, and refuse a save, naming the building and the level (or
  the method and the good of a carry), when: a level's method is not one of the building's; its ground does not fit its method's
  resource (a usable-land method needs a land terrain, any, forest and bog included; wood needs forest; turf needs bog; sea has none);
  its completed paydays are above 13; the numbers are not each of `0 .. levels − 1` once, or the records do not add up to the
  building's levels or method counts; the saved suitability matrix (a row for each method and a value for each good) or the grazing
  sums are not those of the records; or a carry is not below its denominator (or is not nothing where the building has no positions).
  A building whose every level was cut has no records and carries of nothing, written or left out, and is a good save.
  - Staffing is conserved and never rounded; only whole goods are floored.
  - Coverage applies to the whole building.
- **When methods change in play (CK-483).** Each farm and demesne has a fixed decision day between 1 November and 31 January.
  Monasteries have automatic decisions disabled. The default for other eligible buildings is one decision day per calendar
  quarter. Spreading the forecasts across days lets farms plan after harvest without running every forecast on payday.
- **When the plan takes effect.** The building works its current method through the next payday. On the 1st, after payday and
  the monthly pause decisions, it rechecks the saved move against the building's levels, free capacity and available ground.
  A valid plan takes effect then. An invalid plan is dropped. There is no second profitability forecast. For example, a farm
  choosing a move on 14 November settles November under its old method on 1 December before it switches.
- **Original CK-409 rules (historical).** CK-409 introduced switches in play. Its original monthly decision schedule and
  calendar-year lock belong to that milestone. CK-483's schedule and saved plans are described above.
  - **cost (S5):** the level gives up what it had worked for and not been paid (its accounts are dropped and nothing is paid for them),
    and starts its new method with no completed paydays, so its next payday pays it nothing;
  - **lock (S6):** a level that has switched is left out of every look for the rest of the calendar year, and is tried again on the first
    1st of the next. Each level saves the year of its last switch;
  - **room (S7):** a move is tried only where there is room, and each is made before the next look, so a switch can never put a
    building over a limit: field room on some terrain for a land method, forest or bog cells for wood and turf, the place's own or free ones in its reach (CK-734), and, for a sea method,
    at least one sea cell in the catchment, which no level uses up (§3.23);
  - **the herd:** the building's maximums follow its levels at once. A herd above its new maximum is slaughtered that day: every yield
    of the species is output of the building and is paid by payday's own split (the same wage share and weights, the wage carry taken
    on from where payday left it), but it is not a second payday and posts no wage. Where the new method keeps animals and a kind
    has none, the herd starts with two head for each level that keeps animals, and no more than its maximum; no store pays for them;
  - the cut below applies only to authored levels at load, and the room check to newly built levels.
- **Limits:** farming levels by usable land (fertility, §3.24), and fishing levels by building footprint, with at least one sea cell in
  the catchment (§3.23, slice 9; the sea-cell stand-in above is withdrawn). Authored levels that fit under no method's limit are cut, and the load report lists them.
- **Every monastery is productive** (Firm, for now). The load report names any place where no method can hold a level, so that the
  data is fixed.

**Coverage (Firm ratios).**
- `owners_needed = ⌈workers / 10⌉` on the farm, and `⌈monks / 5⌉ + ⌈labourers / 10⌉` priests at the monastery. The ratio is per
  building type, in data.
- `coverage = min(1000, owners × 1000 / owners_needed)`, in ‰. With no workers, coverage is 1000.
- Below 1000, output is multiplied by `1000 − penalty_pm × (1000 − coverage) / 1000`, in ‰. `penalty_pm` is data; at 500, an unmanaged
  share of the workforce produces half (Firm: a scaled loss).

**Owners are an exclusive role (Firm, relayed in review r7).** An employed person is either an owner or a worker, and is counted once.
- Owners are unpaid (r17) and do not produce.
- Workers produce.
- A farm level of 10 workers and 1 owner therefore has **10 paid and 10 producing**. Owners are unpaid and live communally (r17, Firm).
- Owners and workers come from the same pops. Priests come from the clergy pops, and labourers are never owners.

### 3.5 Employment, recruitment and movement (Firm, r17; Proposal rates)

**The positions.** Each building type defines its positions per level, in data (Firm):
- **subsistence farm:** 10 workers per level (peasants);
- **monastery:** **5 monks and 5 labourers** per level; where labourers are missing, monks do their work too (CK-818);
- **storehouse:** 2 workers per level, from its owner pops (§3.18);
- **owners on top, by coverage:**
  - 1 per 10 farm workers;
  - 1 per 5 monks or 10 labourers at the monastery, where the owners are monks in the owner pool.

**An open position** is a slot of its kind without a person in it. An open monk position is a monk slot without a monk (Firm: "as
monks die").

**Hiring, each month in the employment phase, always at a rate (Firm):**
- a building fills at most `max(1, ⌊open × hire_pm / 1000⌋)` open positions of each kind, with `hire_pm = 100` (data);
- a source pop gives up at most `⌊workers × leave_pm / 1000⌋` people a month, with `leave_pm = 50` (data);
- **who leaves (CK-700):** a worker who is offered less than their household's least pay leaves the building, unless the household holds a share of it: owners
  do not ask a wage of themselves. Shares are read before anybody leaves. When a pause or a switch frees an owner's workers, they take an open place in the same building
  whatever it offers. With no open place they go. Joining from outside still needs the least pay, and an owner's workers still go to another building that
  offers over a fifth more;
- **when a paused level works again (CK-713):** at the noon of the 1st on which it resumes, the building's open places first go to its owners'
  people who have no work at home, before anybody else is hired. They are not asked their least pay, and the limit of `hire_pm` does not hold
  for them. Several owners divide the places by their shares; what one cannot fill goes to the others. Nobody is taken from another job or
  another place. They work from the 2nd. Places still open are filled by the ordinary hiring;
- **the offer (CK-700):** every building with work now offers at least 40% of its expected profit per worker (`labour_share_pm = 400`), never more than that
  profit. The wright, mason's yard, lime kiln, charcoal pile, lumber camp, bloomery and smithy had no such share before;
- **the pay check on the 1st (CK-748):** a level goes on when what it brings home in the month pays its bill for tools and the wages
  of its hired workers, and pauses when it does not; at exactly nothing it stays as it was. A level that cuts beyond the place's land
  brings home its distance factor's part of the month, after what the lack of tools takes off it: (value − loss) × factor − bill −
  wages. The bill and the wages are never less for the distance. The rank of a building's jobs reads the same value. The offer does
  not: it stays on the full month. So a camp of hired fellers stops when it brings home less than about two fifths of a month at the
  place itself, or sooner where wages are high; owners who cut for themselves take no wage and go on at any distance;
- **the order:**
  1. owners, as coverage needs;
  2. then workers of each kind, from that kind's own pops at the place. Where a kind has several households there, each person comes
     from the one with the largest part of its grown people of that sex without work, and of equals from the earlier in the list
     (CK-745). Named characters do not count;
  3. then **movement** (below).
- **a job of several kinds (CK-818, CK-821)** names them in order, and each kind is asked only for the places the ones before it leave:

  | Work | Asked in this order |
  |---|---|
  | farms | peasants, labourers |
  | workshops and lumber camps | labourers, clergy |
  | labourers' work of a monastery or nunnery | labourers, clergy |
  | the monks' and nuns' own work | clergy, labourers |

  Where a job seeks women or men first, it seeks them in every kind before it asks the other sex. Anybody who changes kind for a job
  becomes its first kind. Pay is offered for the kinds that are paid; clergy never leave a place for better pay, and they are not asked
  for harvest work. Owners who return to a level that works again, and moves inside a building, go only to a job's first kind;
- **at the start (CK-704)** the places are filled at once. Within a building managers come first, and then the jobs that may hold the
  fewest women, so that the men are not all taken by jobs that women could do. Between households of one
  kind the start chooses as play does (CK-745), also for managers' places and for the peasants who fill an estate's empty places. Its
  first hiring counts named characters among a household's grown people. Hiring in play is not changed by this.

**Movement between pops (Firm, r17).** An open position draws people from other pops when they are paid less than its posted wage:
- **labourer positions** draw from **peasants** at the place (the vision's "labourers are hired from the peasant population");
- **monk positions** draw from **Christian** pops (Firm), and labourers prefer them when there is room (Firm). Culture does not matter;
- **sources:** poorest first, by wage per head, with ties in pop order. A pop's wage per head is
  `⌊Σ_b workers_p,b × posted_b / workers_p⌋` over the buildings where it works, so its owners and its unemployed count as 0. A position
  draws from a source only when that is below the position's posted wage;
- **nearby places (Firm, C4):** when a position has no eligible source at its own place, it draws from nearby places, nearest first,
  at the same rates. The pull is the posted wage: a profitable fishing house attracts people.
  - **The range is per building, in data** (`recruit_range_m`): **monastery 100 km** (owner, 2026-11-10: "all monastaries
    could use a recruitment range of 100 km", for all their positions; `owner-direction-monastery-range-r1.md`), and 30 km for every
    other building (Proposal); slice 6b implements it. Only monk and labourer positions move today, so in practice the range is the monastery's.
  - **Distances are on the ground,** not in map metres: `⌊√(dx² + dy²)⌋` cells × 839 m × the cosine of the latitude of the row midway
    between the two places (Web Mercator cells are about 500 m on the ground in Ireland). So Skellig Michael reaches Inisfallen
    (75 km) and Ardfert (81 km). Its food is left alone until trade (owner: "we need to leave it alone until we implement trade");
- **The counts (E3):**
  - `J` is the people a position takes this month. It is capped by the building's hiring rate and by the source's **monthly leave
    budget**, `⌊workers × leave_pm / 1000⌋`, shared across every destination;
  - destinations are served in building order, then position kind (owners, monks, labourers, workers);
  - places at equal distance are taken in file order.
- **Who moves:**
  - **for a labourer or worker position,** `J` workers plus `⌊J × dependents / workers⌋` dependents move;
  - **for a monk position (Firm, unchanged),** `J` recruits are removed from the source's workers and dependents **in proportion**,
    largest remainder, so the source's share is unchanged. **All of them join as working monks** with no dependents.
- **The transfer:**
  - movers join the destination pop of their culture, religion and new type, or start one;
  - its literacy, satisfaction and the three needs become the people-weighted averages;
  - they take their share of the source pop's goods, good by good, `⌊units × movers / size⌋`, rounded down (Firm). The remainder stays,
    so nothing is duplicated. Pantries and the tier balances move the same way. Carries stay with the source;
  - **account rights (Firm, r18):** the movers' share of the source's storehouse account, `⌊account_g × movers / size⌋`, is withdrawn
    as goods and moves with them;
  - **destination caps:** everything moved is limited by the destination store's volume and per-good caps. What does not fit **stays
    with the source**. If the source still has nobody at the end of the monthly settlement, its trade jobs that have not started end, and
    everything still there passes on: free vehicles as at an estate's release, and goods in store and on account by the overflow route.
    Only what nothing at the place can take is lost, and it is counted in the place's losses (CK-726);
  - **worked days when a move empties a pop (CK-907):** when monthly hiring empties a pop, its leavers' worked days for that month and
    the proportional share of drawn worth against them end as at a death (newcomers filling the slot in the same step do not receive them);
    moves that leave people behind leave worked days untouched. When the last person leaves by marriage, their worked days at each building
    and the whole drawn worth against them follow to the joined pop if it is in the same place and owns no share of that building (within
    the load bound); otherwise they end;
  - **one commit (E3):** each move commits the source and destination places together, or neither. On a checked-arithmetic refusal,
    both are left as they were, and the per-place rollback rule extends to the pair.
- **the cost:** a few multiplications per pop a month (hot path, Firm).

**Releases** use r5's capacity-bounded largest-remainder rule when a pop shrinks.

### 3.6 Wages and the flow of goods

- **The wage pool (Firm, r14; the vision's rule):** "a wage derived from the cost of its inputs and the value of its outputs, leaving an
  overhead for its owners".
  - `value = Σ units × local price` (§3.16), for the period's output;
  - `wage_pool = (value − input cost) × (1000 − overhead_pm) / 1000`;
  - `overhead = value − input cost − wage_pool`;
  - `overhead_pm` is 100 on the subsistence farm and 300 at the monastery (Firm placeholders, by building type later);
  - input cost is 0 in M9 (empty input lists, Firm by design).
- **Who gets what:**
  - **the wage pool** is shared equally per head among the **non-owner workers** only (Firm, r17: owners collect no wages);
  - **owners live communally** on what their pop and the building hold, and the overhead replenishes the building's stockpile. Each
    building computes a **predicted owner wage** (its overhead per owner) for hiring only;
  - **the overhead has one path (E2):** all of it goes into the **building's stockpile**, the owners' communal store. Owners draw from
    it (below). Nothing goes straight to an owner pop's store;
  - **the whole-good split (R14-F2):** for each good `g` of the period's output, in table order:
    - `w_ppm = ⌊(value − input cost) × (1000 − overhead_pm) × 1000 / value⌋`, frozen for this payday. It is `(1000 − overhead_pm) × 1000`
      when inputs are 0: 900,000 on a farm, 700,000 at the monastery;
    - `wage_units_g = portion(units_g, w_ppm, 10⁶, wcarry_g)`, with a per-building, per-good carry in millionths of a unit;
    - `overhead_units_g = units_g − wage_units_g`, so nothing is duplicated;
    - **wage units** go to the **non-owner workers**, each pop by its employed workers, by largest remainder in pop order. Leftover
      whole units go to the building's `pay_carry_g` for the next payday. **Overhead units** go to the building's stockpile;
    - **no paid workers:** the wage units wait in `pay_carry_g`;
    - **no output:** when `value = 0` there is nothing to split, and `w_ppm` is not computed;
  - on a subsistence farm, owners and workers are the same peasant pops, so the wage reaches their stores and the overhead their
    communal stockpile. At the monastery, labourers and working monks share the wage, and the overhead fills the monastery's stockpile.
- **The period** follows the vision's Firm timing: crop outputs at harvest, and livestock products, fish and the rest monthly.
- **The posted wage** is the hiring signal (Firm, for monks). **It is the average monthly pay per paid head over the last 12 months**
  (Firm, owner 2026-11-09, `owner-direction-posted-wage-r1.md`), so a farm paid mostly at the September harvest compares fairly with a
  monastery paid every month:
  - each building saves `wage_history`, 12 values in thousandths of a value unit per paid head, one per calendar month;
  - at each monthly payday, with `P` its paid heads (non-owner workers) and `W` the value of this payday's wage units at local prices,
    the month's entry becomes `⌊W / P⌋`. A month with workers and no output records 0. **With no paid heads the entry is kept** (r19's
    "kept even when nothing is paid");
  - `posted = ⌊Σ wage_history / 12⌋`.
  - **A building keeps the inputs of its next thirty days at payday (CK-795).** On the first of the month each standing building with
    levels, paused ones included, counts what thirty days of full work need of its own store: the inputs of its recipes, its upkeep,
    gear, tools and outstanding repairs, and the wear of its boats. It is the month that the year before the start reserves
    (`thirty_day_reserve`), so containers and fresh food are no part of it, and old stock counts for it before the month's make.
    - Hired homes are paid from everything else first: the clip, the free make, the free old stock. Food is never kept from them.
      They get the kept goods only for what no more whole units of the rest can pay. If any home would then be owed more than it
      is under the plain order, by over a hundredth of its claim, the building pays in the plain order.
    - Working owners leave the whole month in the store, food included, and take the clip and what is past the month of the make.
      What they miss is not owed to them.
    - When a hungry home has opened grain kept for ale, the building makes its stock up again from its free grain, so what an owner takes home can depend
      on who ate first. Nobody goes hungry by it.
    - A monastery or nunnery keeps thirty days of light for its services too, after all of these (CK-801, §Light for services).
    - Nothing of this is saved. After payday the kept goods are ordinary stock, for the homes' food and fuel as for anything else.
    - **A hungry family eats before the brewer.** The food that keeps which a building's plan for the year sets aside for its recipes is
      divided once at supper among all its owners' homes that eat, by their shares. Fresh food, estate and repair holds and the workers'
      part are not in it, and what a home leaves of its share goes to nobody else.
      - A home that would ask for less than its day's burn counts its share as food that it holds, and asks for a day's burn at most.
      - A home with less than half a day's food fetches from its share, up to that half, before it kills an animal.
      - What its plate still lacks of its calories after the first helping is opened from its share. A full plate that is short of a
        nutrient opens nothing. The year before the start does this last step too.
  - **The workers' part of the food (CK-796).** Of all food that a building makes, 400 thousandths (`labour_share_pm`) are its hired workers' from that day.
    - **They eat from it where they work,** every evening, in all passes of the meal (§3.9), and only what the plate needs. Homes that own a share of
      the building have no part in it.
    - **It comes off their pay.** What a home ate comes off its wage, at the price of the day; food it cannot pay for it leaves. In play the part is never more than the
      building owes. In the year before the start it comes off the food they are paid at the end of the month.
    - **Nobody else takes it:** not owners, traders, contracts or other buildings, nor a dead owner's estate. It spoils like the rest. A recipe takes from the
      part and the rest as they stand, and what it makes is divided likewise, so butter from the workers' milk is the workers'.
    - What the store has no room for is the owners' first. Only when the part itself does not fit does some go to the workers' homes, as pay.
  - **The paid heads and the year of each payday are kept beside it** (CK-276; the owner's wage tooltip: **"The 12 months"**, shown
    to them as "One line per month, newest first: 'Oct 768: 3.2 per head (18 paid)'; then 'average 2.9'",
    `.pipeline/coordination/ui-polish-design/owner-direction-tooltips-designer-r8.md`). Each building also saves `paid_history` and
    `paid_years`, 12 values each, by calendar month like `wage_history`:
    - wherever a payday writes a month's wage entry it writes that payday's paid heads (`P`, the divisor) and its year into the same
      month of the other two. Two places write: the production payday, and the storehouse's fee (§3.18), which is posted later the
      same day, after hiring and movement;
    - a payday with no paid heads writes none of the three, so the month keeps what it had: the same month's payday a year earlier
      (with that year), or the starting entry;
    - both start at 0 in every month. A year of 0 means no payday has written that month since the start: its wage is still the
      starting entry below;
    - they are saved with `wage_history` and are display only: no rule reads them, and `posted` is unchanged.
- **Before any history (Firm: starting stockpiles):**
  - each building starts with an authored stockpile (§3.10);
  - every month's entry starts at the value of that stockpile per paid head, spread over the months to the next harvest:
    `⌊V₀ / (P₀ × M)⌋`, with `M` the months from the start month to the first month with a grain harvest (11 for an October start).
    Real months replace these entries as paydays happen;
  - monthly wages are paid from it.
- **Store capacities are volumes** (§3.15). A receipt fits only whole units and checks both volume and the good's cap.
- **Goods that do not fit** (CK-661; owner r108 to r110, r129, r196 and r202) go on in one order. After a home's own store:
  1. the ordinary buildings it owns, split by its shares; then its granaries, then its barns, the larger share first. A craft workshop or a lumber camp takes only a
     good it makes or uses, here and in point 4. What a workshop only uses enters only the room that two months of its own products do not need, less the other
     materials that lie there; goods stacked outside need no room (CK-821);
  2. its account at each storehouse it owns a share of, the larger share first;
  3. its account at any other storehouse of the place, in building order;
  4. only if it owns no building: its workplaces, split by its workers;
  5. the place's church buildings, split by level. A building already tried is not tried twice;
  6. alms into other homes' stores: labourers first, then other homes under 60 days of food, the hungriest first. Food in every storehouse account counts in that
     order. The giver is skipped;
  7. what remains is lost, and counts for the home and the place, by good. (A building's own wood and turf is stacked instead, CK-686, §3.15.)

  A building's own output and rent belong to its owners. What the building cannot hold, and the homes' need of fuel does not take, is divided by their shares. Each part
  goes through that owner's own store and points 1 to 3. What is left of all the parts goes once through points 5 and 6. A building without owners uses its own store,
  alms, the common stock, then loss. A home with nobody left skips points 2 and 3.

  A building step divides by largest remainder, ties in building order. When a building fills, its unaccepted share is divided again
  among the buildings in that step with room. Wages, fee wages, each head's butchering yields, and the daily look below use this rule.
- **Production payday** first fills all workers' stores for every building and good. It then handles extras in building order, good
  order, overhead before worker extras, and worker pop order. Each worker's account is tried when that worker's extra is handled.
  At fee payday, one good's stores are filled and its extras handled before the next good.
  A building's own output of a good of the fuel category that heats a home (hardwood, brushwood, turf, manure; not tallow or charcoal)
  has one step more, after its own store and before its owners' turn (CK-757). Each home's measure is its need of fuel from that day to the eve of
  the month in which the good's season opens again, read from the place's record of its last twelve completed months. A home lacks its
  measure less the heat of all the fuel in its own store; accounts and the hearth do not count. The lot is shared in rounds: the need
  of today, then to the end of each month in turn, to the end of the span. In each round the owners share by the day's shares, each up
  to what it lacks and has room for; then the other homes take theirs, the one with the smallest part of its measure first, and that
  order is made anew in every round. This is a gift like alms and no one's pay, and it is not an owner's turn (CK-744).
- **Daily surplus look:** after all drawing and eating, before monthly births, deaths, hiring, movement and fees, each pop in order
  sheds each good above its per-good limit in goods order. If its store remains over volume, it sheds the least valuable good per unit
  of volume first, with ties in goods order, until within volume. Goods stacked outside are shed only for their own limit. Each pop's
  shed goods pass on in that order before the next pop is examined. A head lost before the economy step counts that noon; a head lost
  in the monthly deaths is reflected at the next noon.
- **Fetching food (E1, CK-797):** a home that holds less than 60 days of food fetches as many calories as it lacks, or all there is. It takes them from
  its accounts at every storehouse, then from the buildings it has owners at and the common stock there.
  - **Only food that keeps** comes home ahead. The home plans once, over all its stores, for what its diet still lacks (§3.17), and then takes other food that keeps.
    It plans only what finds room at the start.
  - **Fresh food** comes home for the plate alone (§3.9). A home with less than half a day's food is the exception: it fetches fresh food before it kills an animal.
  - Homes that own no share in a building draw on their own accounts, and hired workers eat from the workers' part where they work (above).
  - The year before the start keeps its own older order of fetching.
- **A store with several owners is taken by shares (CK-744).** Where more than one household of the place owns a building, each may
  take of a good, on its turn, at most what is there for it × its share ÷ the shares of the owner households whose turn has not come
  yet, itself included, to the nearest whole unit. This holds for food, fuel, light and clothing, for animals killed in hunger, and in
  the year before the start. What it takes in one turn counts together, also when tallow is taken once to burn and once for light.
  Fresh food is divided among all of them as the meal begins (CK-793, §3.9).
  Nothing of this is saved. Who comes later may take what an earlier household did not want, so the order of the households still
  matters where one wants less than its share. Of a single unit the larger owner gets it. A lord fed by his clients counts as one
  whose turn has not come. Payments, wages, trade and a building's own upkeep do not follow this rule, and the common store's
  accounts are as before.

### 3.7 Eating and needs, daily at noon

**Fuel (CK-398).** Every person needs 20 thousandths of a fuel unit each day, from the pop type's data. Hardwood supplies 1,000 per
load and peat 700. Fuel is drawn from owned buildings when holdings fall below 60 days, then opened and burned at noon. Both drawing
and opening rank loads by price per fuel unit at the beginning of the day, with goods order breaking ties. A saved hearth balance holds
fuel already opened; a missed day's need is not owed later. The month's need and burned totals include the first day's burning before
the monthly death step, which clears them. The variable temperature-related need is deferred.

- **Four benefit balances** (Proposal, owner: no objection; review r7 Q2): hunger, necessities, niceties and luxuries. Opening one unit of
  a good adds **all** of its values to the balances, and nothing left over is lost.
- **The scale (r11: hundredths, replacing r9's tenths).** Every benefit balance, good value, need and reserve test is in **hundredths
  of a person-day**, which represents every value in §3.12 exactly (pork niceties 0.35 is 35).
  - A pop's daily need for hunger and for each tier is `need = 100 × size`.
  - "60 days of food" is `6000 × size`.
  - Goods' values are stored ×100 (oats: 1800).
  - Store capacities are volumes (§3.15), not person-days.
- **Units and benefits are separate.** Stores, volumes, prices, wages and the goods ledger count **whole units** of each good. Benefits
  exist only in the four balances, and enter them only when a whole unit is opened.
- **Eating, once a day at supper** (CK-786, CK-793, CK-797; they replace r15's equal share of all that is held and r17's curve by the days of food held):
  1. **How much a home eats (CK-786).** For the end of this month and of each of the twelve after it, and for the day before each cargo whose day is known, the home counts
     the food it holds, what this month's other days still bring, what each later month brings to that day, and cargo home by then, less what it pays out. Last year's months
     stand for the coming ones. That food over the burn of the days until then is the point's figure. The leanest point counts: below 1 the home eats that share of its
     burn, never under half; above 1 it eats its burn and half of what is over, never more than twice. A trip that brings no food sets no point.
     - **The store it keeps** is what it needs today to reach every one of those points at its full burn, at least 60 and at most 365 days of burn. What it holds of a good
       above that good's part of it is offered for sale (CK-391).
     - Births, the lords' winter meal and the figure on the screen read the same leanest point. The two food records hold each month's first day, which is payday, apart
       from its other days.
     - A home that expects less than it burns wants about a month's shortfall more when a month turns, because the last month in view moves on. The step falls
       back day by day.
  2. **Emergency butchering** runs when the home has less than half a day's burn at hand, after it has fetched fresh food (CK-797) and its share of the
     recipe stock (CK-795, §3.6), and has herd access (below).
  3. **The plate** is filled by the shares of the home's diet, with helpings of fresh food for the hungry and second helpings later in the evening (CK-793, §3.9).
  4. **A gap on the plate (CK-797).** What the entries of the diet cannot fill goes first to the food at home that gives most, for a calorie, of what the plate lacks of the five
     needs, as far as the need. Then the other food at home fills it in proportion to what there is, and fresh food still in the stores comes last. The lords' winter meal
     and the year before the start fill the whole gap in proportion.
  5. **Whole units are opened.** What is opened and not eaten lies in the pantry for the next day. When food runs out a home eats what is left ("people gotta eat").
  6. **Ticking goods (Firm, owner-signed 2026-11-09):** herbs, and light as a class (below). Each is used at a fixed rate **per person per day, by pop
     type** (data, in millionths of a unit), `portion(size, rate_g,type, 10⁶, carry_g)` whole units, while it lasts. Its tier values enter
     the balances.

     | Good | Clergy | Labourer | Peasant | Niceties per unit | Luxuries per unit |
     |---|---|---|---|---|---|
     | herbs | 6,000 (2.2 lb a year) | 2,000 (0.73 lb) | 1,000 (0.37 lb) | 10 | 5 |

     **Light (owner, 2026-12-25; CK-728).** Clergy and nobles burn 8,000 millionths of light a person a day, about three pounds of tallow
     a year. A pound of tallow gives 1 of light and a pound of beeswax 5. The good cheapest for its light burns first. Peasants and
     labourers burn neither as light: the hearth is their light, and tallow is the last fuel on it.
     **They keep a store of it (CK-729):** 240 days, held in tallow or wax together. They order, buy and sell against that store, and
     fetch light each day from their accounts at every storehouse and from their buildings.

     **Light for services (CK-801).** Every standing monastery and nunnery, paused levels included, lights lamps for its services each day,
     after the homes have drawn theirs. The place's clergy, dependents among them, are divided equally among these houses: 1 lamp, and one
     more for each 25 people or part of them. A lamp takes 24 light units a day from April to September and 36 in the other months; a pound
     of tallow gives 1,000. What the last pound leaves over is saved with the building and burns on the next days. Where light is missing
     the service goes on in the dark, with no effect and nothing owed. The year before the start does the same.
     - The house keeps 30 days of it out of its own store, after what its work keeps: it offers none of it for sale, and at payday it
       belongs to the month above. A home that owns the house may take from it only what it lacks to its near need of heat (`fuel_near_pm`)
       or of its own light (`comfort_near_pm`).
     - What the 30 days lack is one order in the last step of the noon market, after the repairs and the families' tools (CK-833). The owner who pays gives only what it has
       over in the ordinary market. The morning's demand does not count the order, and the opening market has none.

     **Washing (CK-820).** Clergy (`15`‰ of niceties) and nobles (`11`‰, taken from ale) burn `5,500` millionths of washing (soap) a person a day and keep a `240`-day store in soap. Labourers and peasants keep and burn none.

     - "A monk would use more beeswax than a peasant" (owner): altar and liturgical candles for monks; herbs for the kitchen and
       infirmary.
     - A monastery level (about 6 monk-people and 8 labourer-people) uses about 18 of its 20 lb of herbs a year.
     - Sources: Sapoznik (2019), wax bought by great English houses (200–1,400 lb a year) and a parish church's minimum (about 15 lb).
       Record: `m9-design/ticking-goods-proposal-r1.md`, `owner-direction-clothing-r2.md`.
     - **Since CK-812** weavers and tanners make the clothing; the text below is the earlier plan.
     - **Wool and hides do not tick** and have no tier values: "wool and linen dont tick, they are consumed" (owner). A pop holds them,
       within its storage limits, until **a later clothing slice** (after M9): clothing becomes a separate need beside food and housing,
       filled by wool, linen (a flax crop on the farm) and hides, each giving a different amount of rudimentary clothing. Tailors later
       make clothing that fulfils niceties. A shortfall raises deaths in cold months, by the place's computed monthly temperature, and
       lowers satisfaction.
  7. **Tiers:** for each tier, take up to `need` from its balance. `taken × 1000 / need` ‰ is today's fulfilment, and 1000 when `size` is
     0.
- **Why grain fills most plates:** the diets give cereals the largest shares (§3.17), and per-good storage limits (§3.15) let a pop keep many bushels of grain but
  little fruit.
- **What eating does not look at:** the cheapest food first, and a 60-day gate on niceties, were withdrawn in r14. What a pop has comes from its own stores, wages, alms,
  drawing and movement (§3.5, §3.6).
- **Example:** a gallon of mead adds 1.5 hunger, 4 niceties and 4 luxuries. Whatever is not eaten today stays for tomorrow.
- **Emergency butchering (Firm; r17 floor; E1 threshold).** It runs only when the pop cannot keep up even half a day's burn, as in step
  2. It never takes a species
  below its **breeding floor** of 2 head per level (data), unless the pop's necessities are below 300‰ (real starvation). It uses
  the herds of the buildings where it has owners, one head at a time, until the food at hand reaches that half day, the breeding floor
  stops it, or the herds are empty:
  - **the order** (Proposal): pigs, then sheep, then cattle. The cows that give dairy go last;
  - **each head** yields all goods named by the species, in data order. They enter the pop's store and any excess passes on at once
    by §3.6. Eating then opens units from the store as usual. A later pop can draw food passed on by an earlier pop and therefore
    butcher fewer animals. The ledger records the animals actually butchered and all their yields;
  - labourers have no herd, so they cannot butcher.

  It eats into future production: a realistic famine trap.
- **The needs values move slowly** (Firm). Each tier value moves a data fraction of the way towards today's fulfilment each day. A full
  store holds them up, and a drained store lets them sink over weeks.
- **Satisfaction.** The gap between each tier and the pop type's expectation sets the satisfaction baseline (Firm: an expectation check).
  Data thresholds add extra effects at certain levels: for example necessities below 50%, or luxuries above expectation. Satisfaction
  drifts towards that baseline, as the vision's Firm rule has it.
- **Standard of living** is derived from the tiers and satisfaction, never stored (vision, Firm).

### 3.8 Births and deaths, monthly (Firm separate rates; Proposal curves)

**Fuel shortage (CK-398):** the month's unmet share is `(need − burned) × 1000 / need`, floored, or zero when need is zero. It
scales an annual 100‰ dependent-death rate using its own saved carry. Fuel and ordinary dependent deaths are combined and capped once
before pending deaths and the living-character floor are applied; fuel does not kill workers directly.

Every factor is a small **response curve** in data: about five points, read by integer linear interpolation. So a pop costs about six
lookups and a few multiplications a month, and every curve can be tuned without code.

```
births   = workers    × birth_base[type] × f_food(N) × f_crowd(C) × f_satisfaction(S) × f_literacy(Lit)
deaths_w = workers    × death_base[type]     × g_hunger(N) × g_comfort(W, L) × g_crowd(C)
deaths_d = dependents × dep_death_base[type] × g_hunger(N) × g_comfort(W, L) × g_crowd(C)²
```

**The inputs:**
- N, W and L are the stored tier values;
- S is satisfaction;
- Lit is literacy;
- C is **each pop's own crowding,** against the place's **housing** (below). It replaces r17's capacity (usable land × 8 people a cell,
  plus the fishing levels' food), which is withdrawn.

**Crowding as living space (Firm, owner-signed 2026-11-09).** Signed text: `crowding-design-r3.md` (sha256 e03651ac).
- **The owner's decisions:**
  - crowding is living space: "crowding is supposed to be living space";
  - "housing should be a number provided by the buildings";
  - housing is a soft cap: "excess pops over capacity could have negative effects instead of just not allowing people to live there";
  - pops "naturally choose the best quality housing that they can afford".
- **Housing per building level** (data, hard values, not computed):

  | Building | Housing per level | Class |
  |---|---|---|
  | subsistence farm (any method, coastal included) | 17 | basic |
  | monastery (any method) | 14 | basic |
  | storehouse | 3 | basic |

  - A level counts whenever it exists, staffed or not.
  - Today's values follow the owner's rule, "room for a full staff with an average amount of dependents" (workers per level ÷ (1 − the
    base dependent share)). Future buildings need not follow it.
- **Natural shelter** (makeshift class) = `⌊Σ over the catchment's land cells of shelter_t ÷ 1000⌋` people. It is "homeless straglers
  that live off the land", weighted by terrain, in thousandths of a person per cell:

  | Terrain | pasture | forest | mountain (caves) | marsh | bog | glacier |
  |---|---|---|---|---|---|---|
  | `shelter_t` | 50 | 100 | 100 | 20 | 10 | 0 |

- **Housing classes,** in quality order: makeshift, then basic. Makeshift charges no rent; basic charges rent only in a noble-owned
  building (§3.25). Rented classes above basic come later.
- **The monthly fill,** on the 1st, first in §3.9 step 5, before births and deaths, in whole people, per place:
  1. rented classes (later), to the pops that can afford them;
  2. **basic, workers first:** each building's housing goes to the pops employed there, each worker bringing their pop's average
     dependents;
  3. **spare basic, pooled:** what is left goes to every pop's still-unhoused people, so "a monastary will house the homeless until it is
     full". A pop flagged short on last month's rent (§3.25) is served last: the spare places go first to the pops not flagged, by the
     usual largest-remainder award among them, and what is left goes to the flagged pops by the same award;
  4. **makeshift:** natural shelter takes the rest;
  5. **overflow:** once both are full, the remaining people are spread across both classes in proportion to their capacities.
- **Class crowding:** `c_k = occupants_k × 1000 ÷ capacity_k`, overflow included.
- **Each pop's crowding:** `C_pop = Σ_k people_pop,k × c_k ÷ size`. Births and deaths use the pop's own `C_pop` on the curves below. A
  place with no housing at all gives every pop 2000, and beyond 2000 the curves hold their last point.
- **The place's crowding** (the panel, a future map mode) is all its people × 1000 ÷ all its housing, shelter included.
- **No links and no save:** the fill is recomputed from the current pops and buildings, keeps no pointers either way, and is not saved.
  A pop that dies off gets nothing, and its space goes to the others. (It does read one saved fact, the short flag of §3.25.) The fill
  also returns, for the rent pass, a pop × building table of who is housed where (`housed`).
- **Development** raises capacity only indirectly: it raises the buildable maximum (§3.23), so more housing can be built. M9 builds
  nothing, so development changes no crowding in M9.
- **Later (recorded, not M9):** rental buildings with no production methods, owned by a landowner class; masonry for upkeep; quality
  feeding comfort; per-building visuals; crowding driving migration.
- **The integer rules** (claims, rounding and attribution) are frozen in CK-229's spec.

**The curves:**
- **Hunger:**
  - births collapse when necessities fall below about 50%;
  - deaths rise steeply below the threshold (Firm: a drained store raises deaths only once the needs value is low).
- **Comfort:** niceties and luxuries lower deaths a little.
- **Crowding:**
  - it lowers births;
  - it stands in for disease in deaths;
  - dependents feel it squared, being the most susceptible (Firm).
- **Satisfaction and literacy** start as flat curves: inputs that are wired in, but tuned later.

**The rest:**
- **The rates, applied once:** the data holds both rates for each pop type, `worker_deaths_pm_year` and `dependent_deaths_pm_year`,
  and the dependent rate in data is authoritative for `deaths_d` (CK-229). The shipped dependent rates (60‰ and 75‰, §3.12) were set
  as the worker rate times a frailty of 3; no separate frailty value exists in data or code.
- **Deaths are capped at the pool** (review r7 E1). `deaths_w ≤ workers` and `deaths_d ≤ dependents`. Whole deaths beyond an empty
  pool are discarded, and each carry keeps only its own remainder. At the extremes (hunger 0, crowding 2000), the dependents' monthly
  rate exceeds 1, and a whole pool can die in a month.
- **Clergy:** the active birth rules set the base annual rate to 1‰ per eligible woman.
- **The dependent share:** births enter as dependents, and deaths leave each part as above. The share then drifts a data fraction back
  towards its type's base (children grow up, the sick recover).
- **Order:** births, deaths, then the drift. Every fraction is carried (§6).

### 3.9 The clock (review r7 E2)

- **Each coarse cadence gains an hour of day:** `Yearly { hour }`, `Monthly { hour }` and `Daily { hour }`, from 0 to 23.
  - **The defaults are 0,** so existing registrations, and their accepted tests, keep their midnight behaviour.
  - `Hourly` is unchanged and runs on every tick.
- **The hour is available to every coarse cadence,** but the economy uses only **one `Daily { 12 }` system** (R14-F4), with its
  monthly work inside it on the 1st (below). The gameplay callbacks are also `Daily { 12 }` systems registered **after** it: `on_month`
  (which fires only on the 1st), then `on_day`.
- **Dispatch:** on any tick, the systems due are those whose cadence and hour match. They run coarser first (yearly, monthly, daily,
  hourly), and in registration order within a cadence. That is the accepted order, applied only to what is due.
- **A save at 11:00 or 12:00** rebuilds the same schedule, because registration is code, which the build id covers. The tests cover
  ordinary noon, midnight systems unchanged, month and year boundaries at noon, and a save-load-continue across 11:00 and 12:00.
- **The economy is one daily system at 12:00 (r14). Its steps, in order (E6, the single order):**
  1. **on the 1st:** orders and prices (§3.16), before production and payday; on days 2–31, the daily price step runs inside step 2a from the noon `Book` orders before bidding begins (CK-906);
  2. **on the 1st:**
     - production by the season tables (§3.19);
     - herds (§3.14);
     - payday (§3.6), with alms and the storehouse;

  2a. **the noon market** (CK-473, §3.16; replacing CK-391's pairwise swap): connected trade-neighbour groups run the Market M1
     auction in parallel (resident pops and visiting caravans, shared per-place volume/weight pools, all eligible surplus posted up front
     interleaved by rank, lowest-status bid turns, second-price settlement, exit when `trades == 0`; CK-906 replaces the
     one-sale-a-turn rule of 28 November, r189, with the owner's approval), on the 1st after the price step and payday and on days 2–31
     immediately after the noon `Book`'s price step, before drawing, so what a pop buys today it eats today;
  3. drawing (§3.6);
  4. eating and needs (§3.7);
  4a. each pop's surplus look and pass-on (§3.6);
  5. **on the 1st:**
     - births, deaths and drift (§3.8);
     - hiring and movement (§3.5);
     - the storehouse fee (§3.18);
     - the monthly satisfaction drift.

  **Step 0, on the 1st, before step 1:** the counter rollover of §3.11.
  *(In the accepted code the rollover runs on the 1st **after** step 1's price update and before the month's production: it is the
  first act of step 2. Nothing showed the difference until CK-274, whose values use the prices of that moment, §3.11.)*

  r14's barter step is removed. Step 2a is the Market M1 noon market (CK-473, §3.16), moving goods between resident pops, owned
  building accounts/herds/jobs, and visiting caravans in connected trade-neighbour groups.
- **Keeping work after supper (CK-792).** Butter, cheese, cured fish and salted meat are made in the evening, from what the homes left.
  - **Which recipes.** A recipe is keeping work if its main input is fresh food (food that keeps under thirty days) and it makes food that
    keeps longer. The goods decide it, and no building or method is named. Every other recipe works at noon.
  - **What noon leaves.** At noon's close each level with such a recipe saves the work it has left, its tools and its month's factor with the
    pending supper. No goods are set aside for it: what is traded away before supper, or held for a contract, it cannot use.
  - **After the meal** the levels work what is free then, by the planner of noon. Several recipes of a building share its salt, wood and
    containers. The meal and the keeping work are one step: if one fails, neither has happened.
  - **Only what finds room (CK-822).** In play and in the year before the start a keeper makes no more than finds room: first in its own store, where the fresh food it takes
    leaves room, then in one count along the way of goods that do not fit (§3.6). For what finds no room it opens nothing: the salt and the fuel stay shut,
    and the fresh food is left for second helpings. After the first plan it plans at most four times more, then once without the room its own fish leaves, so a
    batch may come out a little smaller than would fit.
  - **Salted only as far as it is wanted (CK-835).** A place salts no more than its own homes order of salted meat for one year, less what is
    there. No sale to neighbours and no future trade counts.
    - **What is wanted** is one number for each place, saved with it: the pounds that its homes order for the year after the fresh food that
      the place brings in. The start sets it. After that each live look at a place's work sets it anew, also where nobody salts or the look
      changes nothing. Between two looks it stands, however old it is.
    - **What is there** is counted every evening: every home's and building's salted meat that no contract holds, the pound that a home has open
      less what is on its plate that evening, and the part of a pound that a salter has made and not delivered yet.
    - **The cut comes before the work.** The salters share the room in the order of the buildings. Beyond it no hour is worked and no meat, salt
      or barrel is used, and a part of a batch is made if there is room for a part. The job costs what it cost before.
    - **Judging the work.** A look gives the standing salters the same room, in the same order. Work that stands and work that is tried in its
      place get the same amount: what all the salters leave, and what the building's own use now. Wage offers do not look at the orders.
  - **Salting without iron goes slower (CK-835).** With stone and wood a salter does three quarters of the day's work and with bare hands
    half. They use only as much meat, salt and barrels as that takes. Before, they used all of it and lost the difference.
    When work is judged, a salter wants salt and meat only for what its tools let it make, half of that at a demesne without a steward, and never
    for more than the place still wants. A salter that is paused or has no hands asks for a full year, so that it can start again.
- **A meal is a mix, and what will not keep has second helpings (CK-793).** Supper goes in three passes over the homes of a place, and those still hungry have a last helping.
  - **The plate.** Every home fills its plate by its diet's shares. An entry is filled with its own foods, the one that keeps fewest days
    first. What an entry cannot fill comes from the other food (§3.7, step 4). From the stores the plate takes fresh food
    only (food that keeps under thirty days); a hired worker's plate also takes food that keeps from the workers' part (§3.6).
  - **The hungry come before the keeper.** A home that would fall short of a need takes helpings of fresh food at once, the food that
    gives most of what it lacks for a calorie first. The needs are the body's five: vitamin C, vitamin A, iron, iodine, and one that calcium
    or vitamin D with the sun fills. No food is named: milk comes first where it is worth most.
  - **Then the keeper works** (CK-792). At the meal a building keeps back no fresh food for it.
  - **Second helpings.** Of the fresh food that is left, each home takes one part in as many as the food keeps days: all of the milk, half
    of the fish, a fifth of the meat. They take the place of the food on the plate that keeps longest, grain first, and stop where a need
    would fall below what it had. They are the largest that fit to within the rounding to whole calories, not always the very largest.
  - **The last helping (CK-832).** What would spoil in a place's buildings before the next noon feeds the homes that are still hungry. After
    everybody's second helpings each home that eats here and has fewer calories on its plate than it burns takes part, whoever owns the food.
    The home with the least of its need on its plate comes first and eats until it has what it burns, and then the next.
    - **What there is.** Of each fresh food in each building the units that one ordinary night would take, as far as they are free. At a
      storehouse only the common store gives. Contracts, repairs, recipes and all of the workers' part stay as they are.
    - **The plate** is filled by the home's diet as at the first pass. Food is opened by whole units. What is left of the last unit of a food
      is thrown away. Nothing goes into a pantry, and a home does not eat more than it burns.
    - **The owners lose nothing by it.** The next pass of spoilage reckons its loss as if the food had stayed, and takes away only what the
      hungry have not eaten. The workers' part loses the same as it would have. That holds for the one night. The count is saved with the
      building and cleared at that pass, also where the store has been sold down since.
  - **Rights.** As the meal begins, the fresh food free in a store is divided among the homes that share the store and eat there. No home
    takes more than its right in any of the three passes, nor more than its allowance where it has one.
  - **The lords' winter meal** at their clients' comes after all of this, the last helping too, and by its own rule.
  - **The day's ledger** has four rows a place for the evening: the hours since noon, the first pass, the keeping work, and the second
    helpings with the lords' meal. The last row has its own column for the food eaten before it spoiled (CK-832).
- **The gameplay callbacks** register as daily systems at 12:00 **after** the economy: `on_month` (it fires only on the 1st), then
  `on_day`. Lua therefore always sees the day's finished state.

### 3.10 The starting state (authored, deterministic)

For each place:
- **its pops:** type, culture, religion and size, from defaults by kind and size, with per-place overrides:
  - Mayo's English monks;
  - the pagan pockets;
  - monasteries without peasants;
- **its buildings, levels and land** (§3.4), with the levels authored by guess (§3.13), not derived from the pops;
- **its employment:** owners first, then workers;
- **its needs (Firm, owner 2026-11-09, ruling on CK-228 B1, "for now"):** every pop starts a new game with necessities 1000‰,
  niceties 0 and luxuries 0. The starting values are data per pop type;
- **its stores (Firm: starting stockpiles):** authored per pop and per building, by default enough food to reach the next harvest,
  since the start falls after it. The buildings' stores pay monthly wages until production does (§3.6).

No random draw is used (map-design §5.1). Every number goes into the scenario's guesswork log.

### 3.11 The place window and the location panel (Firm, r17)

- **The place window** only selects a place.
- **The location panel** fills the left third of the screen, with tabs (Firm):
  - **Location:** people (workers and dependents), food in days, storage used against capacity, prices against base (§3.16), and last
    month's losses to overflow;
  - **Pops:** each pop's type, culture, religion, workers and dependents, employed and unemployed, food in days, the three needs,
    satisfaction, and last month's births and deaths as a trend arrow;
  - **Buildings:** levels by method (for example "farming 3, fishing 2"), positions filled against open, herds per species against
    their maximum, the store's fill, and the posted wage.
- **The data path** is r5's revision-pinned view (§6). The panel reads the view, never live state.
- **Monthly counters (E5; r19 buckets):** births, deaths and overflow losses are counted in two saved buckets per pop and per place:
  `current` (accumulating) and `last` (the last completed month, which the panel shows).
  - **The rollover** is the first act on the 1st, step 0 of §3.9: `last ← current`, then `current ← 0`. The 1st's own events count in
    the new month.
  - Both buckets are saved and loaded, so a load shows the same last month.
  - They are display only; no rule reads them.
  - **Per good, for the place** (CK-274; for the owner's location tooltip, `.pipeline/coordination/ui-polish-design/`
    `owner-direction-tooltips-manager-r4.md` and `-designer-r8.md`: the owner chose the value of what was produced and consumed
    **"Last month"**, shown to them as "counted through the month, shown for the last complete month … each number breaks down by
    good", and overflow **"Per good, units"**). A place's two buckets also count whole units per good, in the goods' order; a pop's
    buckets do not:
    - **`produced`:** every unit made at the place: what building methods and herds yield on the 1st (slaughter and dairy included)
      and what pops' butchering yields, counted when made, whether it is then stored or lost;
    - **`used_by_pops`:** the units pops use up in the day's consumption: those opened into their balances and the zero-hunger goods
      used up by ticking (§3.7);
    - **`lost`:** the units lost to overflow, by good. Their sum is the existing overflow total, which stays.
    - **There is no count of building inputs.** Buildings take no goods as inputs today, so what a place consumed is what its pops
      used; an input count comes with inputs, a later game-model change (the owner's answer was "Yes, both": `-designer-r9.md`).
  - **Valued at the rollover.** When the month closes, `last` also keeps each good's value of `produced` and `used_by_pops`:
    units × the place's price of that good, in thousandths. The price is the one in force when the rollover runs, the 1st's after
    that day's price update (§3.9). So a shown value does not drift as prices move during the next month. Twelve oats at 96.5 are
    1,158.
  - **`closed`:** each pair of buckets has a saved flag, false in a new game and set by every rollover. It tells a completed month
    in which nothing happened (the panel can show 0) from a game that has not closed a month yet (nothing to show).
  - The 1st's own production and consumption count in the new month, as its births and deaths do.
  - All of this is saved with the buckets and loads back the same. As with any change to the economy's code, a save from an earlier
    build does not load (`docs/places-time-design.md`, the build id).
- **Land in the view** (CK-274; the owner chose **"Usable land"**, shown to them as "usable-land cells × 0.25", broken down by
  terrain, with "the total incl. bog, mountain and sea": `-designer-r8.md`). The land counts a place gets from the map at load
  (§3.24; not saved) now also say how many of its cells have fertility above zero **by terrain**; their sum is the place's count
  of fertile cells. Nothing that already read the land counts changes.
- **What the view gives the UI** (`game.place`, CK-274), beside the fields above:
  - `land = {usable = {<terrain> = cells}, land = {<terrain> = cells}, sea = cells}`: usable cells, all land cells (glaciers left
    out) and the catchment's sea cells. They are counts of map cells; a cell is 0.25 km² (`docs/map-design.md` §5.2), and the UI
    does the multiplying;
  - `last_month = {closed, produced, used_by_pops, lost}`: each a list of `{good, units, value_milli}` for the goods with units
    above zero, in the goods' order (`lost` has no value). While `closed` is false the lists are empty. Integers too large for Lua
    are given as its largest integer;
  - `pop_storage_used_l` and `pop_storage_capacity_l` (CK-691): the litres the pops' own stores hold and have room for, apart from
    the place's totals, for the storage tooltip's line on pops;
  - the location tooltip and its breakdowns show the land counts and the `produced` and `used_by_pops` lists (CK-275;
    `docs/ui-design.md` §3.13). Nothing in the UI shows `lost` yet.
- **A price's orders, in the view** (CK-272, CK-473): each entry of `prices` is `{good, price_milli, base}`, and it gains `bought` and
  `offered` once the place's pops have saved daily `market_orders` (§3.16): the sum of each pop's latest daily buy orders and sell orders.
  - Since CK-294 an entry also has `tags`: the good's tags in the order written, an empty list for a good without any (§3.1).
  - Both are absent before the first daily price step (pre-morning on the 1st, and from the noon `Book` on days 2–31 under CK-906), and are preserved across save and load (CK-473 rule 25).
  - The engine keeps them as 128-bit counts. They become Lua integers only at the Lua boundary, where one too large is given as
    Lua's largest integer.
  - The price tooltip shows them (`docs/ui-design.md` §3.13).
- **A pop's food by good and a building's twelve paydays, in the view** (CK-276; the owner, `-designer-r8.md`: a pop's food "its
  total goes on the card, with the per good breakdown in the tooltip", and the wage's twelve months, §3.6):
  - each pop's entry has `food`: one `{good, units, unit, share_pm}` for each good the pop holds that feeds (stock above zero and a
    hunger value above zero), in the goods' order. `unit` is the good's unit as the data writes it, and `share_pm` is
    `⌊stock × hunger × 1000 / Σ stock × hunger⌋` over those goods: the proportion eating takes them in (§3.7). A pop with no food
    has an empty list. It is worked out from the state when the view is built; nothing is kept for it;
  - each building's entry has `wages`: the twelve calendar months, newest first, each `{month, year, wage_milli, paid}`. `year` and
    `paid` are that month's `paid_years` and `paid_history`, and both are absent for a month no payday has written (§3.6);
  - **the newest month is by the calendar, the same for every building.** It is the month of the most recent payday at the view's
    date: the date's own month once that month's payday has run, the month before otherwise. A month whose payday a building
    skipped still has its line in its calendar place, showing the older payday it kept, with that payday's year. The twelve wages
    are always the twelve that `posted` averages;
  - **the view is built with the date** (§6.1), which is how it knows whether the month's payday has run: the payday runs in the
    tick that begins on the 1st at 12:00, and the date is that of the next hour to run, so it has run when the day is past the 1st
    or the hour is past 12. On the 1st at 12:00 itself it has not;
  - the pop and building cards and rows show them in tooltips: a pop's `food` in the class `pop_food` and a building's `wages`
    in the class `wage` (CK-278; `docs/ui-design.md` §3.13).
- **Widgets:** it uses the M8 theme's windows and lists, with tabs as title buttons. The tab widget is the one new UI piece.
- **Since the owner's UI feedback (2026-11-10, CK-258, CK-259; `owner-direction-ui-ledger-lists-r1.md`):** the pops and buildings tabs
  show their entries as **cards** (the default) or one-line **rows** that open, switched by two buttons at the bottom of the panel; the
  places list is replaced by the **ledger**, a window docked on the right third with a locations tab and a tab of every pop. Details in
  `docs/ui-design.md`.
- **Since CK-328 (2026-11-15):** the panel's first tab is labelled with the selected place's name, and the window draws no
  title beside it (`docs/ui-design.md` §3.13).
- **Since CK-339 (2026-11-15):** the panel's tabs start at the left of its title bar, and the ledger's stay at the right:
  title-bar tabs follow the side of the screen their window is on (`docs/ui-design.md` §3.13).

### 3.12–3.28 Subsystems and starting tables (extracted to `docs/economy/`)

Detailed economy subsystem specifications and starting tables have been moved verbatim into thematic files under `docs/economy/` to keep this document readable. Section numbers are preserved for existing cross-references:

| Sections | Topics | Document |
| --- | --- | --- |
| §3.12–§3.14 | Starting numbers, starting levels and herds | [economy/starting-state-and-herds.md](economy/starting-state-and-herds.md) |
| §3.15–§3.18 | Real-unit storage, local market, diet profiles and storehouses | [economy/markets-storage-and-diets.md](economy/markets-storage-and-diets.md) |
| §3.19–§3.24 | Seasons, movement hot path, suitability/grazing, map modes, buildable land and land fertility/climate | [economy/land-seasons-and-map-modes.md](economy/land-seasons-and-map-modes.md) |
| §3.25–§3.28 | Nobles/demesne/rent (CK-359), straw/timber/wright's workshop (CK-495), lumber camp (CK-498), culture goods (CK-463) | [economy/estates-forestry-and-culture-goods.md](economy/estates-forestry-and-culture-goods.md) |
| §3.29 | The body in pops: one body a pop, height, strength, obesity, the diet diseases and the food system in whole numbers (CK-459, CK-538) | [economy/body.md](economy/body.md) |

## 4. Still open (next sessions)

- **Known limits (C8):**
  - population is capped by fixed jobs until construction exists;
  - wealth is capped by store volume until storehouses can grow, and public granaries arrive.
- **Construction:** how a location funds and builds a new level (owner, 2026-11-08: "a whole other process that we havent discussed").
  Already fixed (owner, 2026-11-09): a new level is placed only if its method has room, and existing levels are never deleted to make
  room. Conversion's cost, lock and room rules are in §3.4.
- What else feeds satisfaction (the vision's culture and religion relations come later).
- The literacy rule.
- How a monastery's specialty goods are produced (methods later, Firm).
- **Lua's role** (r5's Q1): which rules, if any, are written in Lua.
- **The slice plan** (dependency order, review r7 E2). Every slice is accepted except 11, which is parked:

  | Slice | Contents | Depends on |
  |---|---|---|
  | 1 | the cadence hour in `ck-sim` (§3.9) | – |
  | 2 | data, validation, maximum sizes and the starting state with its stockpiles; `GameState`, saves and `rules_hash` | – |
  | 3 | the location panel and its starting view: the first visible result | 2 |
  | 3b | the view's farm and monastery store capacity counts workers, as the receipts do (§3.15) | 3, 4 |
  | 4 | production by season, herds, wages, the payday flow with alms and storehouses; the soak tool | 1, 2 |
  | 4b | the posted wage: a 12-month payday history, seeded from the starting stockpile, saved and shown (§3.6) | 4 |
  | 4c | a storehouse's posted wage is its fee (§3.18) | 4b |
  | 4d | the storehouse fee runs on the 1st in step 5 of §3.9, after hiring and movement, not at payday | 4c, 6 |
  | 4e | each method takes its share of the building's staffing (§3.4), not staffed in method order | 4 |
  | 5 | eating with the intake curve, needs and satisfaction | 4 |
  | 6 | housing and crowding (§3.8), births, deaths, drift, hiring and movement (C9: before the market) | 5, 9 |
  | 6b | the recruitment range per building, monastery 100 km, in ground distance (§3.5) | 6 |
  | 7 | local prices, computed and shown (no barter) | 5 |
  | 7b | market orders: one target per good, and the owner pop reserve (§3.16) | 7 |
  | 8 | the two map modes, on both backends (landed before the Vulkan direction) | 4 |
  | 8b | the yield map takes farmland quality for farming methods (§3.22, §3.24) | 8, 9 |
  | 9a | the computed climate and fertility map data, and glaciation (`docs/map-design.md` §12) | 2 |
  | 9 | buildable land, footprints, development fixed at 1000 (§3.23), and fertility's farm room and yield (§3.24); before CK-229 (slice 6) | 9a |
  | 10a | the map look: the fertility gradient, the hillside dither and glaciers (map-design §12.3–§12.4, §12.6), on native Metal | 9a |
  | 10b | the elevation map mode (map-design §12.5), on native Metal | 8, 10a |
  | 11 | the Vulkan catch-up: slices 10a and 10b, and any other milestone 9 render work, ported to Vulkan, with the Vulkan window tests repaired. **Parked until the owner says so**; not a milestone 9 gate | 10a, 10b |
  | 12a–12f | the owner's UI feedback: the map-mode bar at the bottom (12a), the window (12b) and UI scale (12c), the ledger (12d), cards and rows (12e), superscripts (12f) | 3, 8 |

  Slice 2 includes the starting method choice, with its two pure primitives (`target_price` and the diet-profile projection, §3.4)
  frozen there and reused by slice 6. Slices 1 and 2 can run together, and so can 3 and 4. Each slice carries the §6 coverage for what it adds.

  **Render work lands on native Metal only** (Firm, owner 2026-11-09, `owner-direction-vulkan-r1.md`). Until a native Linux machine with
  a real GPU is in the test loop, Vulkan only has to compile: a change to a shared interface or GPU data format updates the Vulkan code
  just enough for that. The milestone's Vulkan port is slice 11, one catch-up issue. The owner has parked Linux and slice 11 "until i say
  so" (`owner-direction-linux-r1.md`).

## 5. Out of scope for M9

- **Merchants and marketplaces:** trade between places, the marketplace building with its large stockpile, merchant pops, radius and
  transport. These are **the next milestone** (Firm, owner 2026-11-08), designed in their own session.
- Coin, taxes and tithes.
- Method conversion mid-game (its rules are recorded in §3.4), and unproductive monasteries (owner: later).
- Specific production methods, and method changes.
- Construction and expansion: new levels (the owner's separate process, §3.13).
- General migration. M9 moves people only to fill open positions, including from nearby places (§3.5).
- Political awareness, radicalism and movements.
- Literacy growth.
- Spoilage, blight and frost. Blight is an event later; the stores already let it bite.
- The Norse (the owner's event, later).
- **Fishing grounds:** a sea resource area with a fishing radius, and coastal buildings with other methods. Owner, Open; M9 uses the
  catchment's sea cells as a stand-in.
- Butchers, buying and selling live animals, and herds recovering through purchase.
- Villages and countryside farms.
- Any player command.

## 6. Engineering contracts

### 6.1 New in r8 (review r7 E1–E3)

- **The dependent share moves people between the counts** (R9-F2, r10). `workers` and `dependents` stay the authoritative counts.
  - **Each month,** the gap in thousandths of a person is `g = dependents × 1000 − size × base_pm`, signed, in `i128`.
  - **The step** is `t = g × drift_pm + carry`, with `drift_pm = 10`, and `step = t / 10⁶`, truncated towards zero. Then
    `carry′ = t − step × 10⁶`.
  - **The carry** is signed, in millionths of a person, and saved. A change of the gap's sign resets it to 0.
  - **The move:**
    - a positive step moves `min(step, dependents)` people from dependents to workers (children growing up, the sick recovering);
    - a negative step moves `min(−step, workers)` from workers to dependents.
  - **Small maturation is kept:** a gap of 6 people (6,000 thousandths) gives 0.06 a month in the carry, so one person moves about every
    17 months. Nothing is rounded away.
  - Births, deaths and recruitment change the counts directly (§3.5, §3.8). The share is always derived from the counts.
- **Signed drift** for needs and satisfaction:
  - `drift(value, target, numerator, denominator, carry)`;
  - with `d = target − value`, compute `t = d × numerator + carry` in `i128`. The step is `t / denominator`, truncated towards zero, and
    `carry′ = t − step × denominator`;
  - a reversal (the sign of `d` changes) resets the carry to 0;
  - the result is clamped to the value's range: tiers 0–1000‰, satisfaction −100 to +100;
  - each drifting value has its own carry, in units of `1 / denominator`.
- **Output arithmetic, per building and good.** `staffed = min(workers, limit)` (owners do not produce), and `cov` is the coverage
  multiplier in ‰:
  - **each seasonal good, each month (CK-406):** use the per-level weighted suitability, payday count and exact quotient and remainder
    in §3.4. The season shares sum to 1000; herd products have their own calculation and do not use level paydays;
  - each carry has a fixed unit for the building's life;
  - annual figures are data in each good's units (§3.12).
- **Curves:**
  - x values strictly increasing, and y from 0 to 100,000‰;
  - x outside the range is clamped to the end points (Proposal, owner: no objection);
  - interpolation is in `i64`, rounding towards negative infinity;
  - **rates, an exact rational with no saturation (R9-F1, r10 and r12):**
    - The factors are each curve's value in ‰, with crowding twice for dependents; dependents start from their own base rate, with no
      frailty factor. There are at most 5, and validation keeps each at or below 100,000‰.
    - `num = base_pm_year × Π factors`, exact in `u128`. It is at most 1000 × 10²⁵ = 10²⁸.
    - `den = 12 × 1000^(k+1)` for `k` factors. It is at most 1.2 × 10¹⁹.
    - **The people:** `whole = ⌊(pool × num + carry) / den⌋` and `carry′ = (pool × num + carry) mod den`, with `carry < den`, computed
      without overflow by splitting `num = q × den + r`:
      - `whole = pool × q + ⌊(pool × r + carry) / den⌋`;
      - `carry′ = (pool × r + carry) mod den`;
      - `pool × r + carry < 1.85 × 10¹⁹ × 1.2 × 10¹⁹ + 1.2 × 10¹⁹ ≈ 2.2 × 10³⁸`, inside `u128` (about 3.4 × 10³⁸);
      - `pool × q` and the sum are checked (§3.13); an overflow is a named refusal, never a wrap.
    - This is the same `portion` as everywhere else, evaluated exactly. There is **no saturation** and no floor before the final one, so
      the error is the single floor, and the fraction stays in the carry.
    - **Deaths are capped at the pool after `portion` (§3.8).** Whole deaths beyond the pool are discarded, and the carry keeps its
      fraction. Example: a true rate of 1.62 on a pool of 1 gives 1 death, and the carry keeps 0.62.
    - **Births are not capped** (r12 withdraws r11's implied one-birth-per-worker cap). Births use the same exact computation, and an
      overflow is a checked refusal like any other.
- **The conservation ledger, per good in its unit:**
  - initial units plus units produced (`portion`'s whole results) equal
  - pop stores, plus building stores, plus unpaid carries, plus units opened into the balances, plus units lost to overflow.

  Benefits, per balance:
  - units opened × each value equal
  - what remains in the balance plus what was eaten.

  "Potential" output is not "produced": units lost to overflow were produced, and then lost. Each system returns a ledger of produced,
  opened and lost units for its run. Tests sum it; it is not saved or shown, and it is not an engine counter.
- **Transfers in the ledger:** drawing, alms, the storehouse fee and movement move whole units between stores, so the per-good totals
  are unchanged. Units refused for lack of room are never moved. (Barter is deferred, r17.)
- **Herds in the ledger.** Per building and species: the start, plus births, minus deaths, minus slaughter (surplus and emergency)
  equals the herd now. The slaughtered heads × yield are counted as units produced for beef, pork, mutton and hides, so the goods ledger
  still balances.
- **The saved state:**
  - **every pop (r15 adds the per-good hunger pantries and the ticking carries; r16 has no eating carry):** head counts, the dependent-drift
    carry, the four balances, the three tiers, satisfaction, literacy, its store, its
    employment and every carry;
  - **every building (r15 adds the wage-split carries per good):** method, levels, store, herds per species with their birth, death and product carries, each
    output carry, the pay carries and the posted wage;
  - **recruitment** carries;
  - **every place:** its price per good, with each price's drift carry;
  - **every building:** its levels per method;
  - **every storehouse:** its accounts per owner pop and good.

  Orders are derived each day and are never saved.

  The maximum sizes, land counts and views are derived, never saved. Every data file used goes into `rules_hash` (shared rules) or the
  scenario hash (`economy.toml`, cultures, religions and starting entries).
- **Views:**
  - the UI view is built after **all** of that tick's systems, so at 12:00 it reflects that day's economy;
  - since CK-276 the builder is given the simulation's date with the state: the date of the next hour to run, which is the date the
    snapshot shows (the calendar's last date once it has ended). A view is built in three places, each with that date: when the
    game starts, after a quickload, and after the 12:00 tick (§3.11 uses it for the wage months);
  - the callback views are built at their scheduler point;
  - the starting view comes from the starting state, before any tick, so slice 3 needs no live rules.
- **Save-load proofs** now include non-empty building stores, partly opened goods (non-zero balances), a kept posted wage, multiple pops
  per place and a clergy pop of a second culture.

### 6.2 Kept from r5 (review-approved)

- **The remainder rule:** `portion(base, numerator, denominator, carry)`, with one fixed carry unit for each use, and every rate named
  with its period (r5 §3.1).
- **Exact staffing** in production, with no floor before the carry (r5 §3.5).
- **Conservation,** per good in its units and for food in person-days (r5 §3.12).
- **Data bounds and checked arithmetic,** with an all-or-nothing commit per place and an error pause (r5 §3.13).
- **Saves:**
  - `GameState` holds the economy, and a `rules_hash` joins the save header;
  - the build id gains `crates/economy` and `crates/map` (sources and manifests);
  - the code that derives any unsaved gameplay input is part of the build id (r5 §3.8).
- **The view:**
  - gameplay callbacks read a view built immediately before each call;
  - the UI reads `game.place(id, revision)` through a cache bounded by `UI_CALL_LIMIT + 1` views;
  - `economy_revision` rises on every new view, including a load (r5 §3.11).

## Sources

- [Princeton University Press: "Hidden Beginnings: From Cult to Conversion"](https://assets.press.princeton.edu/chapters/s10827.pdf)
- [Bernadette Filotas, pastoral literature and popular belief (PIMS)](http://www.pims.ca/wp-content/uploads/pdf/st151.pdf)
- [Penitential of Cummean](https://en.wikipedia.org/wiki/Penitential_of_Cummean)
- [Séamus Mac Mathúna, "Paganism and Society in Early Ireland"](http://www.ricorso.net/rx/library/celtica/M-Mathuna_S/Paganism.htm)
- [Fian](https://Www.wikipedia.org/wiki/Fian), and [The Heroic Age on fían and díberg](https://jemne.org/issues/10/johnson.html)
- [Kim McCone, *Pagan Past and Christian Present*](https://kimmccone.org/?p=51)
- [History Ireland: "Maigh Eo na Sacsan"](https://historyireland.com/?p=2709)
- [Mayo of the Saxons](https://www.mayo-ireland.ie/en/towns-villages/mayo-abbey/history/monastic-settlement-mayo-of-the-saxons.html)
- [Ní Mhaonaigh, "Of Saxons, a Viking and Normans"](https://www.repository.cam.ac.uk/items/46ac96bd-d487-4220-b357-d23a00642d60/full)
- [Rath Melsigi](https://en.wikipedia.org/wiki/Rath_Melsigi)
- [Cruthin](https://en.wikipedia.org/wiki/Cruthin), and [Kings of Dál nAraidi](https://en.wikipedia.org/wiki/Kings_of_D%C3%A1l_nAraidi)
- [The Conversation: Viking migration and Ireland's population](https://theconversation.com/viking-migration-left-a-lasting-legacy-on-irelands-population-122148)
- [Medievalists.net: population decline before the Vikings](https://www.medievalists.net/2019/08/irelands-population-declined-before-the-vikings-arrived-researchers-find)
- [Hannah and McLaughlin (2019)](https://pureadmin.qub.ac.uk/ws/files/172198429/Hannah_and_McLaughlin_PURE_version_1_.pdf)
- [Britannica video: early Irish foods](https://www.Britannica.com/video/183291/Saint-Patrick-discussion-foods-contemporaries-Ireland)
- [Waterford Treasures: food in medieval Ireland](https://waterfordtreasures.com/bringing-home-the-bacon-food-in-medieval-ireland-2/)
- [A food history of Maynooth, part 2](https://jpmcmahon.substack.com/p/a-food-history-of-maynooth-part-2)
- [UCD: Jessica Gleman, ale in early medieval Ireland](https://www.ucd.ie/archaeology/research/phd/gleman_jessica)
- [Trinity College Dublin FoodCult](https://tcd.ie/trinitylongroomhub/news/2024/foodcultthe-conversation-)
- [Searching for medieval ale (BYO)](https://byo.com/articles/searching-for-medieval-ale/)
- [Raths, Crannogs, and Cashels (encyclopedia.com)](https://encyclopedia.com/humanities/encyclopedias-almanacs-transcripts-and-maps/raths-crannogs-and-cashels)
- [Ringfort](https://en.wikipedia.org/wiki/Ringfort)
- [Stout, *The Irish Ringfort*, reviewed in History Ireland](https://historyireland.com/irish-ringforts-matthew-stout-four-courts-pressgroup-for-the-study-of-irish-historic-settlement-19-95-isbn-1-85182-300-x/)
- [Clare County Library: ringfort distribution in Bunratty Lower](https://clarelibrary.ie/eolas/coclare/archaeology/ryan/part1_ringforts_stoneforts_dist_factors.htm)
- [Deer Park Farms (encyclopedia.com)](https://encyclopedia.com/humanities/encyclopedias-almanacs-transcripts-and-maps/deer-park-farms), and [Excavations 1986](https://excavations.ie/report/1986/Antrim/0000631/)
- [Irish Field Monuments (National Monuments Service)](https://archaeology.ie/app/uploads/2025/01/irish-field-monuments.pdf)
- [Clogher, Co. Clare ecclesiastical enclosure](https://www.irishhistory.com/places/ecclesiastical-enclosure-clogher-co-clare/)
- [UNESCO: Skellig Michael](https://whc.unesco.org/document/154192)
- [Montgomery et al. 2015: Lough Swilly fish traps](https://pure.ulster.ac.uk/ws/files/11494816/Montgomery_et_al_2015.pdf)
- [FAO/IIASA, GAEZ 2007](https://www.fao.org/docrep/pdf/010/a1075e/a1075e01.pdf)
- [Seager et al. 2002: Europe's mild winters](https://ocp.ldeo.columbia.edu/res/div/ocp/gs/pubs/Seager_etal_QJ_2002.pdf)
- [Ohmura, Kasser and Funk 1992: climate at the equilibrium line of glaciers](https://www.cambridge.org/core/services/aop-cambridge-core/content/view/8DCF1C24E32A6781CC365853535CD16F/S0022143000002276a.pdf/climate-at-the-equilibrium-line-of-glaciers.pdf)

## Provenance

- 2026-11-09: §3.6's posted wage and §3.5's wage comparison (`owner-direction-posted-wage-r1.md`), and §3.16's per-food sells, single
  target per good and owner-pop reserve (`owner-direction-market-notes-r1.md`), the owner's choices with the designer.
- 2026-11-09: §3.16's tier buy orders and §3.17's tier shares, the owner's choices with the designer (`owner-direction-tier-orders-r1.md`,
  for CK-230, ck-manager `2k8btgqz6cgyebcpyvhwu2hu4a`).
- 2026-11-09: the owner's rulings, relayed by ck-manager: §3.22's yield definition (CK-231 F3, `sn2ctfm4skwzufr9ufhu8jnd9s` and
  `puf5ybyn8vj3zyrke5xnrgtqca`) and §3.10's starting needs (CK-228 B1, `tp3pvvw3a6d9dszdvhahifek9e`).
- 2026-11-09: the owner's Vulkan direction (`owner-direction-vulkan-r1.md`, relayed by ck-manager, `jryeeakppnwyirhsfet4ku97ia`): §4's
  slices 10a, 10b and 11 and the Metal-only rule, and §3.22's renderer note. Then `owner-direction-linux-r1.md`: slice 11 parked.
- 2026-11-09: §3.24 land fertility and climate (`usable-land-proposal-r4.md`, 23221a44; `map-look-design-r4.md`, 33f0615e), and §3.23's
  load and prepared-land rules (`usable-land-proposal-r2.md`, 5b2faf29), the owner's sign-offs with the designer. Slice 9a added.
- 2026-11-09: §3.23 buildable land, footprints and development (`land-footprint-design-r2.md`, 186187ef), the owner's
  sign-off with the designer; slice 9 added.
- r19, 2026-11-08, for review r18's five remaining items (`economy-design-review-r18.md`, 0ab757f5).
- r18, 2026-11-08: review r17's E1–E6, and the owner's two account answers.
- r17, 2026-11-08: the owner's session on the fresh review (`design-fun-review-r1.md`, 2d526c24). It covers C1–C10, storehouses, the
  location panel and map modes, and defers barter.
- r16, 2026-11-08, for design review r15's findings F1–F3.
- r15, 2026-11-08: the owner chose exact equal-share eating with per-good storage limits; review r14's four findings answered.
- r14, 2026-11-08: the owner's answers to review r13's model questions, and review r13's six engineering gaps.
- r13, 2026-11-08: the owner's decisions after review r12. These are methods by value per level, local prices and local barter, with
  merchants next.
- r12, 2026-11-08, for ck-reviewer-1's last R9-F1 check `rjjss6nf2uckyst9ydr66ybhks`.
- r11, 2026-11-08, for ck-reviewer-1's r10 checks `duspybsibgy9zxt95kpgufhyhs`.
- r10, 2026-11-08: the owner's decisions during review r9 (real units, herds, fishing gardens and the fishing rule, fishing grounds
  Open), and R9-F1 and R9-F2 (`economy-design-review-r9.md`, 561d36c2; verdict `gv8ijci35mzjc7ad3anvraxjj2`).
- r9, 2026-11-08, for ck-reviewer-1's r8 consistency checks `fym93ajy8x73f4fq5s5xnd27yw`.
- r8, 2026-11-08: the owner's answers to review r7's model questions, and review r7's engineering contracts (E1–E3).
- r7, 2026-11-08: the owner approved the numbers and set the starting levels as guesses at building size. Submitted for review.
- r6, 2026-11-08: the owner's direct session with ck-designer-1. It replaces r5's model and keeps r5's review-approved engineering
  contracts.
- r1–r5: see `economy-design-r5.md`.
