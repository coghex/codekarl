# Economy subsystems: storage, local market, diet profiles and storehouses

Extracted verbatim from [docs/economy-design.md](../economy-design.md) (§3.15–§3.18) to keep the economy design index compact.

### 3.15 Storage in real units (Firm: real units, weight and cargo size; Proposal: capacities by volume)

- **Every good has a unit, a weight and a cargo volume** (§3.12), stored as integers in grams and millilitres. Stores count units.
  Hunger and tier values are the food value of one unit; they are not the unit of storage.
- **Fuel stacks outside:** hardwood and peat use no indoor pop or building store volume, but their per-person limits (45 and 60 loads) still apply. Their cargo volumes remain 100 and 150 L for transport. Hardwood supplies wood and fuel; peat supplies 0.7 fuel per load.
  - **What does not fit stays with its maker (CK-686).** Wood or turf that a building made itself and nobody has room for stays in that
    building's stock, above its limit, where other goods would be lost. This stack is the building's ordinary stock: it serves the building, and its
    owners may sell it. It counts as made, but it adds nothing to what a payday may pay out. It is not saved apart: in a building that has a level making the
    good, whatever it holds above its limit is the stack. A building that does not make the good has none.
  - **A stack spoils faster:** each day 1,100 of a million loads of wood and 1,900 of turf (`stack_spoil_ppm`, placeholders), against 28 and
    55 under the limit. A stack left alone for a year loses a third of its wood or half of its turf.
- **Capacities are volumes:**
  - a pop's store, 720 L per person;
  - a farm's store, 100 L per employee;
  - the monastery's store, 1,170 L per employee.

  These are r7's 450, 60 and 730 days of a normal diet, at about 1.6 L per person-day, mostly oats.

  **An employee here is a worker,** not an owner (owner, 2026-11-10, `owner-direction-ck227-notes-r1.md`): a building's volume and its
  per-good limits count the workers it employs now, without the farm's owners or the monastery's priests.
- **Per-good limits (Firm, r15):** on top of the volume, each good has a storage limit **per person** for a pop, in its unit (data).
  - **Starting values:**
    - grain: oats 20 bu, barley 8 bu;
    - peas and beans 3 bu, vegetables 4 bu (r17: root crops kept in clamps; C5), apples 0.5 bu;
    - dairy 40 lb, and each meat 30 lb;
    - fish 30 lb, and seabirds 5;
    - ale 5 gal, mead and wine 2 gal each;
    - honey 5 lb, herbs 1 lb, wool 5 lb, beeswax 2 lb and hides 1.
  - **Representation (R15-F3):** each limit is a `u64` in **thousandths of a unit per person** (apples 500, oats 20,000).
  - **The caps:**
    - **a pop:** `cap_g = ⌊limit_m × size / 1000⌋` whole units;
    - **a building:** `cap_g = ⌊limit_m × employees × days_b / (450 × 1000)⌋`, with the **exact** ratio `days_b / 450`: 60 for a farm
      and 730 for the monastery. r15's 0.15 and 1.6 were rounded wrongly;
    - computed in `u128` and checked, with limits at most 10⁹ milli-units.
  - **Every receipt checks both the good's cap and the store's volume.** That covers wages, a building's own make, goods that do not fit, alms, the
    storehouse, drawing, movement, and butchering.
  - **What a refusal does:**
    - **drawing and movement** only shrink to what fits, or are skipped. They never destroy goods: what cannot be received stays where
      it was;
    - **surplus** of a pop (wages, butchering, fees or the daily look) or of a building's own make (CK-661) passes through §3.6 and only the remainder is lost (wood and turf stay with the building that made them, CK-686). A swap is
      sized to what the receiving store can hold and passes nothing on.
- **Weight** has no use in M9. It is there for carts, merchants and ships later.

### 3.16 The local market (Firm direction, owner 2026-11-08; Proposal mechanism)

**Each place is its own market** in M9. No goods move between places until merchants exist.

**Fuel orders (CK-398):** a pop targets 240 days of fuel, counting its hearth and all fuel loads. Its shortfall is ordered in the
cheapest fuel per unit at the day's opening prices, rounded up to whole loads. Spare whole loads are offered dearest per fuel unit
first only when their removal leaves the target covered.
**Fuel in the noon market (CK-411, CK-473):** a pop's fuel shortfall and surplus are counted against its funded fuel orders (CK-445) in whole loads, with each load's heat and value spent in tier order so alternative fuels share one heat order and a payment basket counts only loads the seller's remaining orders can take. A hungry pop (under 20 days of food, CK-677) bids only on food. Fuel stacked outside still counts its volume and weight against the seller's place's market pool. The ordinary price orders above remain unchanged.

**A home sells fuel to a home with less (CK-762, owner CE, CG and CM).** Homes still aim at a year of fuel, and what a home holds above its
year is sold to anyone, as before. Beside that a home that holds more than the bar sells down to the bar or to its own floor, whichever
is more, and only to homes that hold less than the bar, each up to the bar.

- **The bar.** When the noon's market opens, each place gets one figure: the share of a year's fuel that its homes and those of the
  places directly beside it hold together, each home counted for no more than its year, but never more than a month (`fuel_near_pm`,
  83 thousandths). It stays fixed for the noon. So the seller is never left with less of its year than its buyer.
- **The floor.** A home keeps what it expects to need until its own camp or bog gives again. A home that expects no fuel of its own keeps
  its whole year. For the others the floor is the most that its need, from today to the end of any month in the coming year or to the
  365th day, exceeds what it expects from tomorrow to that day. It is never more than its year.
- **What a home expects** is reckoned by the rules at every noon, with every level at full work. A building's day counts no more than its
  store takes of that fuel (60 loads of hardwood a level of a camp), since the rest of a day's cut goes to the hearths that need it most
  (CK-757). One owner counts all of that. Of a shared building an owner counts its share of its share, in whole units a day. What the
  recipes of its buildings take of home fuel in the month comes off, those of the building that makes the fuel among them. It is a careful
  household's reckoning and no guarantee: a home may still sell its camp's wood at noon to eat, and a demesne's rent may take fuel.
- **What such fuel is for:** the buyer's own fire, on its order of fuel for need. Traders, jobs, buildings, repairs and comfort fires get
  only what lies above the seller's year. A sale gives that part first. The part from under the year always leaves the seller's own store.
- **The price** is the ordinary asking price, reckoned on the part above the year alone; with none of it, the day price.
- **What the seller takes for it.** In such a deal alone, the seller's wishes for its own home count whole, also the part its budget
  does not pay for: goods of the household, clothing and extra fires. The wood it gives is its means. Of each wish the paid part is
  filled first, and none is filled twice. The payment itself is the fair payment of CK-656 and CK-720. A seller that wishes for nothing
  the buyer has sells it nothing.
- The markets of the year before the start do not have this rule.

**Money for goods nobody sells (CK-678):** a household's money is first shared over all its wishes, and prices are made from that list. Then, before the noon
market, wishes for goods that no seller in the group of places offers are set aside, and their money goes to the household's other wishes in the usual order of steps.
The orders shown and the prices stay those of the first list. For a food that the body lacks, the next one takes its place (CK-834, under Orders below).

**A home pays for the input of a food nobody sells (CK-789):** money set aside for a food that nobody in reach sells pays first for what the household's own
building makes it from. A farm with a dairy and no salt so buys salt with the money for cheese.

- The input must be on offer in reach and keep for a year in the building's store, and the plan must order it for work that makes that very food, a by-product too.
- Each part of an order is paid only by the foods its own work makes. What the foods do not pay, the order's usual step may.
- What is left of the money goes to the household's other needs as before.
- The bid stands at the market like any other. Who bids more, or has the higher status at the same bid, is served first.

**A farm counts on what its market has for sale (CK-790):** when a farm or a demesne looks for better work in winter, it may count on buying what that day's noon left
for sale in its place and the places joined to it.

- Of each good it counts the smaller of what is still for sale and what its paying household had money for. What lies in its own store is not for sale to it.
- The good must keep for a year in its store. Per good, the larger of this and what the place's other buildings have to spare counts, never the sum.
- It is a forecast only. Nothing is bought or kept back, and another may buy it first. Then the new work stands idle, and the next winter's look can give it up.
- Boiling bones never counts on fuel from outside: it burns only what the building itself has to spare.

**One need that several goods serve (CK-802):** a smithy's handles may be of hardwood or bone (the class `handle`, marked `alternatives` in the rules).
The first list asks for the whole need in the cheaper good. Before the noon market that order is set against what others in reach offer: the cheaper good as far
as it is on offer, the rest of the need in the next. The last unit is rounded up. The household's money is then shared once more.
The foods of a class are bought in a similar way (CK-874, section 3.17).
Before this, the household's other wishes for the same goods are counted off what is on offer: its funded food, clothing and heat, then the direct orders of its
buildings (CK-872). So no unit on offer is counted for two uses, and a use that finds nothing left does not keep money from the others.

**One day's work that several materials serve (CK-813):** a weaver's wool, flax and hemp and a tanner's hides and skins are one need too, counted in days of work.
The first list asks for the material that leaves the most for a day's work. Before the noon market the order goes to that one as far as it is on offer in reach, and the days
left over to the next. If a tanner lacks three days' work and one hide is offered, it asks for that hide (two days) and two skins (half a day each). This holds where every recipe of
the method takes one good and nothing else, needs no containers, runs all year, and its material keeps for a year. Owners who supply their own workshops, and the imports before the
start, still bring only the first material.

**Table salt (CK-696):** a household that is not short of food wishes to hold a year of table salt, 1/40 lb a person a day, after its needs and together with its comforts.
A household under 20 days of food has no such wish and may give away all the salt it holds.
At the start of a game, places by the sea that have wood to spare have boiled salt for their tables (CK-697).

**A hired hand's pay (CK-699):** one good pays the wage. A household short of food takes food; otherwise the food it lacks comes first, then its other lacks, then any food,
each by the worth of what is lacking. If a trip cannot pay all its hired households so, they are paid by the greatest count of units lacked, as before.

**Owners supply their own buildings (CK-658, CK-687, CK-782):** each noon before the market opens, owners move goods without payment from one of their
buildings, or from home, to another of their buildings at the place. Every building that works with goods gets what it needs for repairs and for a month (30 days of
full work) of its materials, with the containers its goods are packed in: a salt pan its firewood, a curer its salt, a dairy its milk. Its store must have room, and
goods that spoil come only for as many days as they keep. Dug goods are the exception: they are kept by the year.
- **Any good that serves will do.** A pan lacks heat, not brushwood: spare firewood fills it although brushwood is cheaper. Tallow is never sent as fuel.
- **Homes first.** Wood, turf and dried manure leave an owner's buildings only as far as the home has its year of heat. A home with less than 20 days of
  food sends no food. From its own store a home gives its buildings only what it would sell that noon, never its year of table salt, and nothing that burns.
- **A short supply is shared.** What an owner can send of a material is divided among that owner's buildings that use it, in proportion to what each can still
  take: first from its workshops, then from its other buildings, then from home. Two pans that lack 6 and 3 loads get 3 and 1 of the four a home can spare.
- Goods that no recipe takes, such as tools, are supplied up to the whole want from a workshop, and for repairs from elsewhere.
- **What a household keeps for its own workshops (CK-712).** What its craft workshops hold of a material that another of its craft workshops at
  the place still wants for a year of full work is not on offer: not in the exchange, not to visiting traders, not in the price, and not
  for the household's own trade jobs. Today that is charcoal for a bloomery or smithy and iron bars for a smithy. A paused workshop still counts.
  Each unit is kept once, for one workshop; what is left over is on offer. The workshop's own order falls by what is kept for it, so
  such goods neither lower nor raise the price. Dug goods and wood are never kept.

**A family buys its buildings' tools after the shopping (CK-833):** each noon, after the ordinary market and the repairs and before the light of the
churches, a building with work for iron tools and no whole one left asks for a month's worth of them. One of its owners pays with what the family can spare.

- **How many:** the tools that 30 days of its work wear out at full staffing, less what lies opened, rounded up. Never more than its plan still wants or its room
  holds. Upkeep of the walls is not in it. One whole tool there, even at a large farm, and it asks for none.
- **Who pays:** the owner who can offer the most at base prices, one for each building. The bid keeps to the repairs' rule for the price.
- **What a family keeps:** food for every day up to the end of the first month from now on that brings grain, at least 183 days and at most twelve months. Only what is above that is
  offered. A hungry family offers no food at all, but it may still pay with wood, wool or whatever else it has over. The heat and clothing that it keeps for repairs
  it keeps here too, and a family short of either buys nothing.
- **The seller must want the goods.** Tools come from sellers in the place and the places joined to it, with the transport that the day has left.
- The morning's orders and prices do not count these tools. The start of a game has no such orders.

**Digging to order (CK-680):** clay, stone, quarry stone, limestone and bog ore are dug by the day and only to order. No building gets a level for them, at the opening
or later; the five methods stay in the rules as the figures for digging (`dug_by_the_day`).
- **Who digs:** farms, demesnes, monasteries and nunneries (`digs`). Each may spend one day in fifty of its own work on it (`digging_limit_pm = 20`). At most a part
  of a day carries over into the next month. In one noon a building digs no more than that morning's worker-days, less the days it still owes.
- **How much:** a worker digs 10 units of clay or stone a day, 5 of quarry stone, 8 of limestone or 3 of ore. Clay and ore are dug from May to September, the
  others all year. A place's own ground also limits what it may dig of each good in a year.
- **For the owners' own buildings,** after owners have supplied them: the building digs for itself if it can, then the place's digging buildings with the same owners in
  the same shares. The goods go straight into the building that wants them, and nothing is paid.
- **For a paying order,** once the day's budgets are fixed and before the market opens: only for what a household's budget pays for that day, and only while nobody it can
  buy from offers that good. The buildings in which the buyer holds a share dig first, then the others at the place and its direct neighbours, the one with the
  most days left first. The goods belong to the digging building's owners, who sell them in the market. What is not sold stays there, and no more is dug for that
  order while it is on offer.
- **The days come off the work.** The next morning, after repairs, the days dug are taken from all the building's work alike. Wages do not change. What is dug counts as
  made, but not towards wages.
- The second sharing of money (CK-678, above) comes after the digging, so money for ore is not passed on just before somebody digs it.

**On the 1st of each month before morning production (§3.9), and on days 2–31 at noon from the noon `Book` before market turns begin (CK-906):**
1. **orders** are computed, and **prices** move.

**Orders (derived each day, never saved):**
- **Buy orders, per pop** (Firm r14: from diet profiles):
  - **food (CK-786, CK-810; they replace E6's 240 days):** `buy_g = max(0, target_g − holding_g)` units. The home's one food target is the store it needs today to reach
    each month's end of the coming year at its full burn, 60 to 365 days (`economy-design.md`, section 3.7), shared over the goods by its diet (§3.17).
    `holding_g` counts what is opened, the home's own store, its accounts and its own part of the food in the buildings it owns.
    Food that spoils is counted, wherever it lies, only for the days it keeps. r14's 30-day rule is removed;
  - **what the body lacks comes first (CK-799).** A home whose body is short of vitamin C, vitamin A, iron, iodine, or of the one need that vitamin D and calcium fill,
    looks whether the food it holds covers that for the days of its plan. If not, it orders the food that mends most for its price at the place, then the next. The diet
    orders the calories that are left.
    - A food counts for this only if a calorie of it has at least as much of the nutrient as the home needs for each calorie it burns. So nobody buys oats for their iodine.
    - These units come on top of what the home holds, and that day it offers none of that food. They are paid after the near needs of food, fuel and clothing and before
      the rest. Among wants of the same step the home bids for them first.
    - A home with less than 20 days of food orders as before: calories come first. The opening market, the year before the start and wages in goods are as before.
    - Makers read the same wish: their forecasts reckon each short home with a year's plan and nothing held, at base prices, among food that keeps 30 days or more.
    - **If the first choice is not on offer, the home takes the next one (CK-834).** The home still asks for its first choices, so prices, the traders and those who grow
      food see that they are wanted. Then, before the noon market's first round, it looks at what others offer in its place and the places joined to it. What is missing of
      its first choices it replaces with the next foods in the same order, only as much as it still lacks. Its money moves with it. An offer seen then may still be sold to
      somebody else, or its owner may turn to that food itself and keep it.
    - **Such food pays for no repairs and no tools the same noon (CK-834):** none of a food that stood first on either list, bought or already held.
  - **niceties and luxuries** (Firm, owner 2026-11-09, `owner-direction-tier-orders-r1.md`): the tier profile's goods, up to the
    type's expectation over 240 days, minus holdings. Exactly, for each tier `T` and each good `g` in the type's tier profile:
    - `G_T = ⌊exp_T × need × 240 / 1000⌋`, with `exp_T` the expectation in ‰ (§3.12);
    - `u_T,g = ⌈s_T,g × G_T / (1000 × v_T,g)⌉` units, with `s_T,g` the good's tier share in ‰ (§3.17) and `v_T,g` its tier value
      (×100); 0 when any factor is 0;
    - **a unit gives both tiers, so the target is the larger want:** `t_g = max(u_niceties,g, u_luxuries,g)`, and
      `buy_g = max(0, t_g − holding_g)`. A good also in the diet buys up to the larger of its food target and `t_g`;
    - sell orders are unchanged.
- **Sell orders (r17, C6: one basis with buying):**
  - **a pop (Firm, owner 2026-11-09, `owner-direction-market-notes-r1.md`):** **per good (CK-391; before it, per food only)**, its holding above that good's target
    `T_g = max(food target, comfort target)`, the same target its buy order uses. So a pop never buys and sells one good on the same day,
    and a pop short of food overall still offers a food it holds more of than its diet wants. **CK-391:** a pop's holding above its target is offered for every good, with a hunger value or without (wool, hides, herbs and
    beeswax included), because the exchange below swaps the same spare. (r17's "above a 240-day total, in proportion" is replaced.);
  - **a building (CK-810, owner DG):** its stockpile, or a storehouse's common stock, is divided among its owners in whole units, once a day, by their shares. An owner's home
    counts its own part towards its food up to the leanest month end, after its opened food and before its own store. The building keeps what the home counted and offers the
    rest. So a barn keeps its owners' food until the harvest. Loading, the owners' own supply and the noon market all take from that one count. Alms still go by 60 days.
- **Each good is counted once (r19):**
  - the participants are **pops**, counting their store plus their own account, and **buildings**, counting their stockpile plus
    their communal account;
  - **the storehouse's physical stock is not a participant**: it is exactly the sum of the accounts, which are already counted by
    their owners.
- **One basis (r17):** a good is bought and sold against one target, for food the home's food target (CK-786) and for comforts 240 days. A place in balance sits near base,
  and the seasonal swing is real but bounded.
- **`k` starts at 500‰** (data, C5), so a fully one-sided market moves the target to 50% or 150% of base, well inside the clamps.
- **The day's orders are saved per pop for display** (CK-272, CK-473; owner r202, design §4.4):
  - after each daily price step (pre-morning on the 1st of the month, and from the noon `Book` on days 2–31 under CK-906), every pop keeps its saved buy and sell orders by good (`PopConsumption.market_orders`: funded buy units and sell units, counting owned buildings' orders by owner part as the market counts them);
  - the location panel's market view (`bought`, `offered`) sums the place's pops' saved `market_orders`, so a loaded game shows the same orders without waiting for the next daily price step;
  - the simulation never reads `market_orders` back: the noon market works its own orders afresh from live state when it begins (CK-445 §1.2), so a save/load continues identically to an unbroken run. Own prices, sales, and bids are never saved;
  - like any simulation/rules change, CK-473 advances the build id and rules hash so saves from earlier builds are refused.

**The noon market (CK-473, Market M1; `design-market-r5.md`).** Once a day at noon, replacing the pairwise local swap (CK-391/CK-394), places linked by direct trade-neighbour edges (`visit_radius_m`) form connected trading groups that run in parallel across cores with deterministic 3-phase staging, group execution, and home-list reinsertion (rolling back the entire state on error, earliest group first).
- **Shared place pool (Rule 3).** Each place's noon market pool is the sum over its buildings of `units × market_capacity_ml_per_unit` (volume) and `units × market_capacity_g_per_unit` (weight): farms 60 L / 60 kg per unit; monasteries, nunneries, and demesnes 120 L / 120 kg per unit. Every trade debits the volume and weight of both the sold load and the payment basket from the **seller's** place's pool. Sales whose place pool can no longer fit one sold unit together with one unit of any single good the seller wants are not posted and are closed immediately after a pool debit (a home's fuel from under its year also stays on sale while one unit of it fits together with one unit of any good the home wishes for with or without the budget for it, CK-762); pops of a full place may still bid on live sales in neighbouring places.
- **Participants and own prices (Rules 6–9).** Every resident pop and every caravan waiting at its destination participates. Against the day price `D` (milli-units): a seller with surplus `S` and target `T` asks `D × (1000 − 500 × min(1, S/T)) / 1000` (50% of `D` when `T = 0`, at least 1); a buyer with want `W` and target `T` is willing to pay `D × (1000 + 500 × min(1, W/T)) / 1000` (150% of `D` when `T = 0`). A caravan sells only its outbound cargo (never supplies or goods already received that day) and wants only its plan's wanted goods.
- **Rounds and turns (Rules 11–15b).** Participants are ordered **lowest status first** (ties: places in economy order, pops in place order, caravans in arrival/expedition-number order). Before bidding starts each round, every participant posts all unposted eligible surplus goods at their initial asks, sorted per participant by descending `D`-value and interleaved by rank across participants in turn order (CK-906; this replaces the one-sale-a-turn rule of 28 November, r189, with the owner's approval). Each turn then places at most one bid on an open sale in the same place or a direct neighbour (caravans: destination only; never one's own sale). Hungry pops (<20 days of food, CK-677) bid only for food; non-hungry pops rank wanted goods by lowest funded CK-445 tier then biggest gap valued at `D`, skipping unavailable goods across tiers from Round 1 on with no Round-1 comfort hold (owner Option A; all eligible necessities are already posted). The synthetic opening market uses these same posting and bidding rules without the daily price step. A bid's quote is `min(willing_price, seller_valuation_of_buyer_basket)` and requires a positive feasible quantity at the ask (ignoring the pool at bid time); among qualifying open sales of that good, the buyer picks the lowest ask, then earliest posted.
- **Second-price settlement and Rule 18 quantity scan (Rules 16–20).** Sales settle in posting order, one winner at a time. Before each winner, remaining bids are re-quoted (never rising above their original quote) and dropped if below the ask or infeasible ignoring the pool; live bids rank highest re-quote first, ties to higher status then turn order. Each winner pays the next live re-quote below its own (or the ask if alone), taking the greatest whole quantity `q` passing all arithmetic checks (payment basket in buyer's biggest-`D`-surplus order valued at seller's willing prices rounded up, buyer and seller funded receipt routes in CK-445 §5.1 tier order including CK-430 herd-building communal stock, and seller's place pool) and caravan home-packing checks (`assigns_home`). **A fair payment in whole units (CK-720):** a payment is fair when it is worth at least the price and either no more than a tenth of what is given lies above it, or it is worth no more than the buyer's bid for the amount; the first is taken where both fit. A deal fair only by the bid is agreed at what was paid. A buyer may pay from goods of its own open sale, shrinking whichever settles later.
- **End of noon (Rules 21–23).** Rounds continue until a round makes zero trades (`trades == 0`; CK-906, replacing the `sales_posted == 0 && trades == 0` stop of r189/r191 with the owner's approval). The synthetic opening market uses this same exit rule. Unsold goods return to their sellers; caravans give away surplus food that does not fit home (`give_unsold`), record losses, mark traded, and depart homeward the same noon.

**Prices (saved, per place and good; r14 representation):**
- **When the daily step runs (CK-906):** on the 1st of the month (`day == 1`), before morning production so closing payday settlement, counter rollover, committed wage offers, and afternoon hiring share that day-1 price basis. On days 2–31, once at noon from the noon `Book` orders (using post-morning, post-own-supply stocks) before market turns begin; the synthetic opening market leaves out the daily price step.
- **Representation:** a price is a `u64` in **thousandths of a value unit** (`price_m`), always at least 1.
  - Values are `units × price_m`, in `u128`.
  - Quantities stay in units, and values stay in milli-units. They are never mixed.
- **Bounds:** base price 1 to 10⁶ units; `k` 0 to 10,000‰. Every intermediate is checked in `i128` or `u128`, and an overflow is a named
  refusal.
- **The target, in a frozen order:**
  1. `B` and `S` are the buy and sell values at the current price. If both are 0, the target is the current price.
  2. `r = ⌊(B − S) × 10⁶ / (B + S)⌋`, in `i128`, rounding towards negative infinity, so `|r| ≤ 10⁶`.
  3. `target = ⌊base_m × (10⁹ + k × r) / 10⁹⌋`, with `base_m = 1000 × base`.
  4. Clamp to `[max(1, ⌊base_m × 200 / 1000⌋), ⌊base_m × 5000 / 1000⌋]`.

  Example: base 120 with buy:sell 8:7 gives `r = 66,666` and a target of 127,999.
- **Smoothing:** the price moves towards its target by signed drift (§6.1), 100‰ of the gap a day, with a saved carry.
- **The start:** every price starts at base. `target_price` is the slice-2 primitive (§3.4), reused here.

**Barter is deferred to the merchants milestone (Firm, r17, C6).**
- r13–r16's barter rules are withdrawn, and so are the building buy orders that served barter.
- Alms and storehouses do the local work barter was meant to do.
- **Prices are still computed and shown** (§3.11, §3.22).

**What prices drive in M9:** method choice (§3.4), wage valuation and the posted wage (§3.6), and recruitment's comparison (§3.5).
Eating no longer uses prices (r14).

### 3.17 Diet profiles (Firm, owner 2026-11-08; Proposal shares)

**Each pop type has a diet profile** (data, in `economy.toml`): its share of food demand by good, in ‰ summing to 1000, and a tier
profile of the goods it wants for niceties and luxuries.

| Good | Peasant | Labourer | Clergy |
|---|---|---|---|
| oats | 400 | 350 | 350 |
| barley | 150 | 150 | 150 |
| dairy | 200 | 200 | 200 |
| meat (beef, pork, mutton, equally) | 100 | 150 | 50 |
| peas and beans | 70 | 70 | 70 |
| vegetables | 50 | 50 | 80 |
| fish | 30 | 30 | 100 |

**Tier profiles:** labourers ale and honey; clergy ale, mead, apples, and herbs; peasants none. Each tier's goods have **fixed shares**
in ‰ (Firm, owner 2026-11-09; data, tunable), started at a monastery level's yearly output × the tier value, so a balanced place sits
near base. Equal shares were rejected: labourers would want about 18 lb of honey per 240 days against about 3 lb made a head a year.

| Type | Niceties | Luxuries |
|---|---|---|
| labourer | ale 952, honey 48 | honey 1000 (expectation 0, so no orders) |
| clergy | light 16, ale 677, mead 71, apples 133, herbs 88, washing 15 | mead 286, apples 536, herbs 178 |
| noble | light 12, ale 577, mead 200, honey 100, apples 100, washing 11 | mead 600, honey 200, apples 200 |

Light is a class, tallow or beeswax, and its share is taken from ale (owner, 2026-12-25; CK-729). Washing is soap (CK-820), whose share is also taken from ale.

The shares are from the research (cereals the bulk, oats before barley, dairy large, then meat). Monks eat more fish (fast days) and
labourers more meat.

**The profiles drive three things (Firm):**
1. **What the subsistence farm grows.**
   - Its mixed-farming method's annual crop food is a total in person-days per level, scaled by suitability.
   - That total is split among the crops it can grow (oats, barley, peas and beans, vegetables), by its worker pops' profiles
     renormalised over those crops, weighted by workers. The result is `cshare_g` in ‰, summing to 1000 by largest remainder in table
     order.
   - **Units (R14-F3; r17 by season):** each month,
     `units_g = portion(F × staffed × levels_m × cshare_g × season_pm_g[month], suitability_g × cov, levels × workers_per_level × 10⁹ × 1000 × hunger_g, carry_g)`,
     where `F` is the annual crop food per level in hundredths of a person-day.
     - Because a good's season shares sum to 1000 over the year, a full year at full staffing, suitability 1000 and full coverage gives
       `F × cshare_g / (1000 × hunger_g)` units: the whole crop, paid in its months.
     - The denominator is fixed per building and good.
   - The split is recomputed at each harvest from the pops then employed.
   - Herd products follow the herd (§3.14), not the profile.
2. **Demand:** the buy orders of §3.16.
3. **The start-up projection** of §3.4.

**Eating by taste, buying by price (CK-874).** What a home holds is opened, protected and eaten in the order of its taste. What a class (meat, dairy, fish)
still lacks after that is bought by price per calorie alone among the foods of that class: the cheapest first, at equal price the one that keeps the shorter time, then the earlier in the table. The share of
each class and of each food named by itself is as before. This holds for the noon market and for the yearly and the opening forecast.
- At noon a class that is left short, because others bought the food or too little is on offer, is ordered once more from what is left, in the same order.
- Its money is then shared out once more. A food that is nowhere on offer keeps its wish, so the money for it may pay a building that makes it.

**Grain that must be milled first (CK-894).** Nothing in the game uses this yet. No grain is marked, so homes eat, buy and sell as before.

- **The mark.** The data can give a grain `unmilled_kcal` in place of `kcal`. Nobody eats such a grain at an ordinary meal. It does not count as food in
  wages, alms, the cost of living or the supplies of a journey. It can still be traded. The data are refused if no recipe makes flour of it, if no diet asks for that
  flour, or if a diet asks for the grain itself.
- **One plan for each home.** It sets the food that is ready and the food that will come against what the home burns, day by day. Flour counts only from the day when it is there.
  All that a home has of one food counts as one amount, and the plan takes off the most of it that can spoil by each day. The size of the food order, the line of 20 days, alms and the food that may pay for tools all use this plan.
- **What a home keeps.** On a day when its ordinary food covers less than half of what it burns, grain is kept for the rest of that half. This goes on to
  the end of the month of the next grain harvest. Example: a home burns 81,200 kcal a day, and a bushel of oats holds 40,600. With no other food and 30 days to go it keeps 30 bushels of 100.
- **What is free.** The rest may be sold, paid out or loaded for a journey. What is kept is known by where it lies: at home, in a storehouse account or in a building's
  share. Sales, wages, rents, contracts and loads all stop at the free part of each place.
- **Flour on order.** A mill can promise a home whole bags by a day. The promise claims its grain, so that nobody else can use it. Earlier days come first. If an earlier
  meal needs the same grain, the later promise is cut. Nothing makes such promises yet.
- **Not saved.** Plan and promises are reckoned anew. Whoever plans the milling must save its own work and hand in the promises again after loading.
- **The last resort (CK-895).** When all ordinary food of a day is eaten and a home still has less than half of what it burns, it eats its own grain unmilled, up to that half
  and no more, once a day. Grain that waits to be brewed or ground goes too. Only after that may hunger cost it an animal. What is left of an opened bushel stays for the next last
  resort. Example: a home burns 12,000 kcal and has nothing else. It eats 6,000 of a bushel of 67,600 and keeps 61,600.
- **Grain for food.** A home may give kept grain for ready food, in one deal and for nothing else. Its free goods pay first, and then go so many whole bushels as the rest of the
  price needs. The food goes into its own store. Example: 13 bushels for 50 bags of oatmeal where a bushel counts 100 and a bag costs 26. Nobody is offered the grain, and it pays for
  no other good, no order of a job and no later delivery.
- **A stock with several owners.** It is divided anew every day, so what one owner gives away is missing from the others' parts too. Of marked grain only so much leaves as lets the
  next division still give every owner what it keeps or has promised to a mill. Example: two homes own a farm with 16 bushels in equal parts, and one of them needs 6. Then 12 have to
  stay, and each may give 2.

**Normalisation (R14-F3):**
- **Meat:** the profile's meat share is split equally between beef, pork and mutton, `⌊share / 3⌋` each, with the remainder to beef.

### 3.18 Storehouses (Firm, r17)

- **A simple local building at farms and monasteries,** owned by the pops of the building it serves.
  - It is the kiln and souterrain or barn of §2: worker-owned, like the subsistence farm.
  - Every farm and monastery has one at the start, with levels guessed like other buildings.
- **Levels and methods.** Each level is one kind of storage. Storage has no output, so §3.4's value score does not apply (r19):
  - **grain:** oats, barley, peas and beans;
  - **cellar:** dairy, salted meat, dried fish, apples, vegetables;
  - **drink:** ale, mead, wine.

  - **The choice (r19):**
    - storehouse levels are assigned at the start, **after** every producing building at the place has its methods, so there is no
      cycle;
    - each level, one at a time, goes to the kind with the largest remaining **projected annual volume**: the served buildings'
      projected output of that kind's goods, in litres, minus the capacity already assigned to that kind;
    - ties go grain, then cellar, then drink.

  A level adds storage capacity for its kind (volume, and the per-good limits of §3.15), proposed as 50 people's worth of a pop
  store.
- **Staff:** 2 workers per level from its owner pops. They are paid a small share of what is stored, 10‰ a month (data), in those
  goods. They are filled only from its owner pops, so a storehouse is never a movement destination (§3.5). **Its posted wage** (§3.6)
  records that fee as the month's pay per worker, and starts at 0, since its stock belongs to its depositors (CK-242).
- **The fee, one ledger (E2):** on the 1st, for each good and each account, `fee = portion(account_g, 10, 1000, fcarry)`. It is
  debited from both the account and the physical stock, then credited once to the storehouse workers. For each good in order, their
  stores are filled before that good's surplus follows §3.6; only then is the next good paid. Physical stock always equals the sum of
  the accounts.
- **Accounts:** owner pops, the building's communal account, and **labourer pops** (Firm, r18) each have an account per good. What does not fit a home goes to its account
  at the storehouses it owns a share of, and on a voucher to its account at another storehouse of the place, by the one order of §3.6 (CK-661). A home eats, fetches food and
  burns light from its accounts at every storehouse, in play and in the year before the start, and all of them count towards its days of food (§3.7).
  It also pays, trades and loads its trips out of all of them, first from its own store and then from each account in the order of the buildings (CK-831). Its own workshops it still
  supplies out of its own store only.
- **Public granaries,** owned by labourers and taking deposits from anyone, come later (owner).

