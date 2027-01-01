//! The deterministic local historical part of opening stocks.

mod allocation;
mod calendar;
pub use calendar::window as year_before;
pub(crate) mod caps;
pub(crate) mod consumption;
mod credit;
mod digging;
mod firewood;
pub(crate) mod food_made;
pub(crate) mod food_pay;
mod herd;
pub use herd::year_clip;
mod losses;
mod make;
mod material;
mod pans;
pub use pans::seen_by;
pub use pans::without_pans;
mod pantry;
mod payday;
pub(crate) mod production;
pub(crate) mod protection;
mod readiness;
pub(crate) mod receipts;
pub(crate) mod recipes;
mod salt_containers;
pub(crate) mod stage_a;
mod surplus;
pub(crate) mod workers_part;

use crate::{
    DataError, Date, LandCounts, PlaceState, Rules, daily_recipe::keeping::Hour,
    food_plan::GrainPlace, missing_data, stored_feed,
};
use ck_sim::{Canonical, exact_ratio::ExactRatio as Ratio};
use consumption::Households;
use credit::Credit;
use digging::DiggingYear;
use food_made::FoodMade;
use food_pay::FoodPay;
use make::MonthMake;
use pantry::{Pantries, Withdrawal};
use payday::Payday;
use production::Production;
pub use protection::{
    Holding, Household, Protection, Rows, climate_degree_hours, compute_protection, stock_rows,
};
pub use readiness::{
    FoodReadiness, FuelCause, FuelReadiness, ProductionReadiness, ReadinessReport,
    readiness_report, staffed_made_goods,
};
use receipts::{HomeDay, Receipts};
use recipes::RecipeDay;
use salt_containers::SaltContainers;
pub use stage_a::{StageAInput, replay_world};
use workers_part::WorkersPart;

/// Version of the historical opening rules.
pub const OPENING_STOCKS_RULE_VERSION: u32 = 51;

/// Historical provenance in scenario place order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageAHandoff {
    /// The rules used to construct this handoff.
    pub rule_version: u32,
    /// Per-place gross production and surplus, in scenario order.
    pub places: Vec<StageAPlace>,
    /// The jobs with empty places and the shearing levels without a shearer, from the opening's final hands (CK-707).
    pub staffing: Vec<String>,
    /// The herds that did not live through the year before, and so begin healthy (CK-886).
    pub herds: Vec<String>,
}

/// Historical production and export provenance for one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageAPlace {
    /// Scenario place identifier.
    pub place_id: String,
    /// Whole units emitted during replay, in rules goods order.
    pub gross_produced: Vec<u64>,
    /// Unreserved exportable units after Stage A.
    pub export_surplus: Vec<u64>,
}

impl StageAHandoff {
    /// Construct the handoff from the replay ledgers in place order.
    #[must_use]
    pub fn from_ledgers(ledgers: &[PlaceLedger]) -> Self {
        Self {
            rule_version: OPENING_STOCKS_RULE_VERSION,
            places: ledgers
                .iter()
                .map(|ledger| StageAPlace {
                    place_id: ledger.place_id.clone(),
                    gross_produced: ledger.gross_produced.clone(),
                    export_surplus: vec![0; ledger.gross_produced.len()],
                })
                .collect(),
            staffing: Vec::new(),
            herds: Vec::new(),
        }
    }
}

impl StageAHandoff {
    /// Verify that this handoff belongs to the given state's place layout and rules.
    ///
    /// # Errors
    /// Rejects a different rule version, number or order of places, or goods dimensions.
    pub fn validate_for_state(
        &self,
        rules: &Rules,
        state: &crate::EconomyState,
    ) -> Result<(), DataError> {
        if self.rule_version != OPENING_STOCKS_RULE_VERSION {
            return Err(error("the handoff is of another rule version"));
        }
        if self.places.len() != state.places.len() {
            return Err(error("the handoff has another number of places"));
        }
        for (place, record) in state.places.iter().zip(&self.places) {
            if place.id != record.place_id {
                return Err(error("the handoff's places differ from the state's"));
            }
            let goods = rules.goods.len();
            if record.gross_produced.len() != goods || record.export_surplus.len() != goods {
                return Err(error("a handoff vector is not as long as the goods"));
            }
        }
        Ok(())
    }
}

impl Canonical for StageAHandoff {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.rule_version.encode(out)?;
        self.places.encode(out)?;
        self.staffing.encode(out)?;
        self.herds.encode(out)
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            rule_version: u32::decode(input)?,
            places: Vec::decode(input)?,
            staffing: Vec::decode(input)?,
            herds: Vec::decode(input)?,
        })
    }
}

impl Canonical for StageAPlace {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.place_id.encode(out)?;
        self.gross_produced.encode(out)?;
        self.export_surplus.encode(out)
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            place_id: String::decode(input)?,
            gross_produced: Vec::decode(input)?,
            export_surplus: Vec::decode(input)?,
        })
    }
}

/// Physical reconciliation for one place, all quantities in rules goods order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceLedger {
    /// Scenario place identifier.
    pub place_id: String,
    /// Physical units present before a per-place replay. At Stage A what the first replay of the year left, without the herds (CK-788).
    pub start_stock: Vec<u64>,
    /// All whole units emitted, including units subsequently lost.
    pub gross_produced: Vec<u64>,
    /// Whole units emitted during raw and herd production, and by the homes from their meals.
    pub gross_raw: Vec<u64>,
    /// Whole units emitted during goods and class recipe production.
    pub gross_recipe: Vec<u64>,
    /// Whole units withdrawn from physical stock into historical recipe pantries.
    pub recipe_opened: Vec<u64>,
    /// Exact milliunits used by historical recipes.
    pub pantry_consumed_milli: Vec<Ratio>,
    /// Exact milliunits spoiled in historical recipe pantries.
    pub pantry_spoiled_milli: Vec<Ratio>,
    /// Exact milliunits still held in historical recipe pantries at replay end.
    pub pantry_remaining_milli: Vec<Ratio>,
    /// Exact milliunits discarded at the Stage A checkpoint.
    pub pantry_discarded_milli: Vec<Ratio>,
    /// Whole units committed to household food, salt, heat, wear and comforts.
    pub household_opened: Vec<u64>,
    /// Whole units consumed by building upkeep purposes.
    pub upkeep_opened: Vec<u64>,
    /// Whole units opened as feed for animals (CK-887).
    pub feed_opened: Vec<u64>,
    /// Kcal opened into household food pantries.
    pub opened_food_kcal: Vec<u128>,
    /// Kcal eaten out of household historical food pantries.
    pub food_consumed_kcal: Vec<u128>,
    /// Kcal lost to household food pantry spoilage.
    pub food_pantry_spoiled_kcal: Vec<u128>,
    /// Kcal still in household food pantries when the replay ends.
    pub food_pantry_remaining_kcal: Vec<u128>,
    /// Kcal discarded at the Stage A checkpoint.
    pub food_pantry_discarded_kcal: Vec<u128>,
    /// Units lost to spoilage.
    pub physical_loss: Vec<u64>,
    /// Fresh units for which no lawful storage remained.
    pub overflow_loss: Vec<u64>,
    /// Physical units present after replay (non-herd goods at Stage A).
    pub end_stock: Vec<u64>,
}

impl PlaceLedger {
    /// The books of a place before its year.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn new(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
        let empty = vec![0; rules.goods.len()];
        Ok(Self {
            place_id: place.id.clone(),
            start_stock: physical_stock(rules, place)?,
            gross_produced: empty.clone(),
            gross_raw: empty.clone(),
            gross_recipe: empty.clone(),
            recipe_opened: empty.clone(),
            household_opened: empty.clone(),
            upkeep_opened: empty.clone(),
            feed_opened: empty.clone(),
            opened_food_kcal: vec![0; empty.len()],
            food_consumed_kcal: vec![0; empty.len()],
            food_pantry_spoiled_kcal: vec![0; empty.len()],
            food_pantry_remaining_kcal: vec![0; empty.len()],
            food_pantry_discarded_kcal: vec![0; empty.len()],
            pantry_consumed_milli: vec![Ratio::ZERO; empty.len()],
            pantry_spoiled_milli: vec![Ratio::ZERO; empty.len()],
            pantry_remaining_milli: vec![Ratio::ZERO; empty.len()],
            pantry_discarded_milli: vec![Ratio::ZERO; empty.len()],
            physical_loss: empty.clone(),
            overflow_loss: empty.clone(),
            end_stock: empty,
        })
    }

    fn finish(&mut self, rules: &Rules, place: &PlaceState) -> Result<(), DataError> {
        self.end_stock = physical_stock(rules, place)?;
        self.check(rules, place)
    }

    /// Close the ledger of one replay of Stage A, which began with these goods beside the structural herds.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn finish_checkpoint(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        begun: &[u64],
    ) -> Result<(), DataError> {
        self.end_stock = physical_stock(rules, place)?;
        if begun.len() != rules.goods.len() {
            return Err(error("goods dimensions do not match"));
        }
        for (g, &begun) in begun.iter().enumerate() {
            if crate::trade_data::expedition::species_of(rules, g).is_some() {
                if self.start_stock[g] != self.end_stock[g] || self.gross_produced[g] != 0 {
                    return Err(error("Stage A changed structural herd stock"));
                }
                self.start_stock[g] = 0;
                self.end_stock[g] = 0;
            }
            if self.start_stock[g] != begun {
                return Err(error("Stage A began with other goods than it was given"));
            }
        }
        self.pantry_discarded_milli = std::mem::replace(
            &mut self.pantry_remaining_milli,
            vec![Ratio::ZERO; rules.goods.len()],
        );
        // What was left of the units opened for the hungry has been thrown away already (CK-832).
        for (discarded, remaining) in self
            .food_pantry_discarded_kcal
            .iter_mut()
            .zip(&mut self.food_pantry_remaining_kcal)
        {
            consumption::add_kcal(discarded, std::mem::take(remaining))?;
        }
        self.check(rules, place)
    }

    fn check(&self, rules: &Rules, place: &PlaceState) -> Result<(), DataError> {
        for (g, good) in rules.goods.iter().enumerate() {
            let supplied = i128::from(self.start_stock[g]) + i128::from(self.gross_produced[g]);
            let accounted = i128::from(self.end_stock[g])
                + i128::from(self.physical_loss[g])
                + i128::from(self.overflow_loss[g])
                + i128::from(self.recipe_opened[g])
                + i128::from(self.household_opened[g])
                + i128::from(self.upkeep_opened[g])
                + i128::from(self.feed_opened[g]);
            let food_accounted = self.food_consumed_kcal[g]
                .checked_add(self.food_pantry_spoiled_kcal[g])
                .and_then(|total| total.checked_add(self.food_pantry_remaining_kcal[g]))
                .and_then(|total| total.checked_add(self.food_pantry_discarded_kcal[g]))
                .ok_or_else(|| error("historical food pantry ledger overflow"))?;
            if self.opened_food_kcal[g] != food_accounted {
                return Err(error(&format!(
                    "{}: {} food pantry does not balance",
                    place.id, good.id
                )));
            }
            if u128::from(self.gross_produced[g])
                != u128::from(self.gross_raw[g]) + u128::from(self.gross_recipe[g])
            {
                return Err(error("historical gross output subtotals do not balance"));
            }
            let opened = Ratio::from(u128::from(self.recipe_opened[g]) * 1000);
            if opened
                != &self.pantry_consumed_milli[g]
                    + &self.pantry_spoiled_milli[g]
                    + &self.pantry_remaining_milli[g]
                    + &self.pantry_discarded_milli[g]
            {
                return Err(error(&format!(
                    "{}: {} pantry does not balance",
                    place.id, good.id
                )));
            }
            if supplied != accounted {
                return Err(error(&format!(
                    "{}: {} does not balance",
                    place.id, good.id
                )));
            }
        }
        Ok(())
    }
}

/// The refusal of a replay, with its reason.
#[must_use]
pub fn error(problem: &str) -> DataError {
    missing_data("opening_replay".into(), problem)
}

fn add(amount: &mut u64, added: u64) -> Result<(), DataError> {
    *amount = amount
        .checked_add(added)
        .ok_or_else(|| error("physical units overflow"))?;
    Ok(())
}

fn add_stock(stock: &mut [u64], receipts: &[u64]) -> Result<(), DataError> {
    if stock.len() != receipts.len() {
        return Err(error("goods dimensions do not match"));
    }
    for (amount, &added) in stock.iter_mut().zip(receipts) {
        add(amount, added)?;
    }
    Ok(())
}

fn physical_stock(rules: &Rules, place: &PlaceState) -> Result<Vec<u64>, DataError> {
    let mut total = vec![0; rules.goods.len()];
    for pop in &place.pops {
        add_stock(&mut total, &pop.stock)?;
    }
    for building in &place.buildings {
        if let Some(accounts) = &building.storehouse_accounts {
            let stock = crate::storehouse_physical_stock_checked(rules, accounts)?;
            add_stock(&mut total, &stock)?;
        } else {
            add_stock(&mut total, &building.stock)?;
        }
    }
    Ok(total)
}

/// Replay the preceding calendar year of one place's local direct, herd and stock recipe production,
/// storage, spoilage and monthly pay. The latitude, in ten-thousandths of a degree, gives the sun of each month. All historical bookkeeping
/// is private to this call.
///
/// # Errors
/// Returns a data error for invalid calendar, goods, staffing, storage or
/// arithmetic, or failure of physical conservation.
pub fn replay_place(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    latitude_e4: i32,
    start: Date,
) -> Result<PlaceLedger, DataError> {
    let lands = std::collections::BTreeMap::from([(place.id.clone(), land.clone())]);
    let places = std::slice::from_ref(&*place);
    let common = crate::common_grazing::year_before(rules, places, &lands, start)?;
    Ok(replay_place_inner(rules, place, land, latitude_e4, &common[0], start)?.ledger)
}

/// What a replayed year leaves behind.
pub struct ReplayEnd {
    /// The books of the year.
    pub ledger: PlaceLedger,
    /// The homes as the year left them.
    pub households: Households,
    /// The food paid out in the year.
    pub food_pay: FoodPay,
    /// The food made in the year.
    pub food_made: FoodMade,
    /// The herds that the year left empty.
    starved: Vec<String>,
    /// The day after the last.
    pub date: Date,
    /// The cold of the year, in degree hours.
    pub degree_hours: u64,
}

/// What every building makes of the land and the herds on one day, routed in building and good order.
fn raw_make(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    day: Date,
    production: &mut Production,
    (receipts, part, boilers): (&mut Receipts, &mut WorkersPart, &mut SaltContainers),
    ledger: &mut PlaceLedger,
) -> Result<(), DataError> {
    for (b, building) in place.buildings.iter().enumerate() {
        let output = production.day(rules, building, land, b, day)?;
        for (g, amount) in output
            .into_iter()
            .enumerate()
            .filter(|(_, amount)| *amount > 0)
        {
            add(&mut ledger.gross_produced[g], amount)?;
            add(&mut ledger.gross_raw[g], amount)?;
            part.grow(b, g, amount)?;
            let dropped = receipts.route_cut(rules, place, part, b, (g, amount), boilers)?;
            add(&mut ledger.overflow_loss[g], dropped)?;
        }
    }
    Ok(())
}

/// Give the herds that the grass does not feed what is free of straw, husks and hay, as the stores stand before the day's work (CK-887).
/// The year before tells nobody what grain its homes will need, so that the animals get none of it.
fn feed_herds(
    rules: &Rules,
    place: &mut PlaceState,
    (day, degree_hours): (Date, u64),
    production: &mut Production,
    (households, make): (&Households, &mut MonthMake),
    ledger: &mut PlaceLedger,
) -> Result<(), DataError> {
    let eaters = production.hungry(rules, place, day.month)?;
    if eaters.is_empty() || !stored_feed::any(rules, place)? {
        return Ok(());
    }
    let rows = protection_now(rules, place, day, degree_hours, households, make)?.free;
    let free = |at: GrainPlace, pop: usize, good: usize| {
        let of = |holding| rows.get(&holding).map(|row: &Vec<u64>| row[good]);
        match at {
            GrainPlace::Store => of(Holding::Pop(pop)),
            GrainPlace::Account(building) => of(Holding::PopAccount { building, pop }),
            GrainPlace::Share(building) => {
                of(Holding::Building(building)).or_else(|| of(Holding::Communal(building)))
            }
        }
        .unwrap_or(0)
    };
    let prices = rules.goods.iter().map(|good| good.base_price * 1000);
    let prices = prices.collect::<Vec<_>>();
    let Some(feed) = stored_feed::reserve(rules, place, eaters, &prices, &free, false)? else {
        return Ok(());
    };
    let used = feed.eat(
        rules,
        place,
        |_, eater| eater.heads,
        |place, building, good, units| {
            let store = &mut place.buildings[building];
            if store.storehouse_accounts.is_some() {
                return crate::debit_storehouse(store, None, good, units);
            }
            let kept = make.kept[building][good];
            let left = store.stock[good].checked_sub(units);
            store.stock[good] = left.ok_or_else(|| error("feed exceeds free stock"))?;
            make.left(building, good, store.stock[good])?;
            make.used(building, good, kept)
        },
    )?;
    // Nobody divides a building's stock among its owners later that day.
    stored_feed::forget(place);
    add_stock(&mut ledger.feed_opened, &used.opened)?;
    production.serve(used.meals);
    Ok(())
}

/// The last day of the year before, and its cold.
fn last_day(window: &[Date], climate: &[u64]) -> Result<(Date, u64), DataError> {
    let day = window.last().copied();
    let day = day.ok_or_else(|| error("empty historical replay window"))?;
    let cold = climate.last().copied();
    Ok((day, cold.ok_or_else(|| error("empty historical climate"))?))
}

/// A night's spoilage in the stores and in what the homes have open.
fn spoil(
    rules: &Rules,
    place: &mut PlaceState,
    (monthly_make, households, pantries): (&mut MonthMake, &mut Households, &mut Pantries),
    ledger: &mut PlaceLedger,
    caps: &caps::CapTable,
) -> Result<(), DataError> {
    losses::spoil(rules, place, monthly_make, ledger, pantries, caps)?;
    households.spoil_food(rules, ledger)
}

/// The year's book, with what is left in the pantries, closed.
fn finished(
    mut ledger: PlaceLedger,
    rules: &Rules,
    place: &PlaceState,
    pantries: &Pantries,
    households: &Households,
) -> Result<PlaceLedger, DataError> {
    ledger.pantry_remaining_milli = pantries.remaining(rules.goods.len());
    ledger.food_pantry_remaining_kcal = households.remaining_food(rules.goods.len())?;
    ledger.finish(rules, place)?;
    Ok(ledger)
}

/// The replay of one year at one place, with the homes and the pay that the checkpoint still writes.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
#[expect(
    clippy::too_many_lines,
    reason = "The steps of a day stand together in their order."
)]
pub fn replay_place_inner(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    latitude_e4: i32,
    common: &crate::common_grazing::Year,
    start: Date,
) -> Result<ReplayEnd, DataError> {
    let window = calendar::window(start)?;
    let mut ledger = PlaceLedger::new(rules, place)?;
    let mut production = Production::new(rules, place, window[0])?;
    production.graze_common(common);
    let (mut monthly_make, mut payday) = (MonthMake::new(rules, place)?, Payday::new(rules, place));
    let mut digging = DiggingYear::new(rules, place)?;
    let climate = climate_degree_hours(place, start, &window)?;
    let (date, degree_hours) = last_day(&window, &climate)?;
    let mut pantries = Pantries::default();
    let mut households = Households::new(rules, place)?;
    let caps = std::rc::Rc::new(caps::CapTable::default());
    let homes = HomeDay::new(rules, place, land, window[0], start)?;
    let mut boilers = SaltContainers::new(rules, place, &window)?;
    let mut food_made = FoodMade::new(rules, place, date)?;
    for (day, degree_hours) in window.into_iter().zip(climate) {
        monthly_make.part.begin_day(day);
        // 1. Advance old physical holdings before any new units can arrive.
        let stores = (&mut monthly_make, &mut households, &mut pantries);
        spoil(rules, place, stores, &mut ledger, &caps)?;
        let mut receipts = Receipts::with_food_and_caps(rules, place, &households, caps.clone())
            .covering_homes(homes.on(day))
            .beside(&monthly_make.firewood);
        // 2. Close the previous month's fleece, pay the share of what was made from what is kept, then clear both.
        if day.day == 1 {
            production.advance_month(rules, day)?;
            payday.pay(rules, place, day, &mut monthly_make, &mut ledger, &receipts)?;
            let books = (&households, &pantries, &receipts);
            let credit = &mut payday.credit;
            material::fetch(rules, place, land, (day, degree_hours), books, credit)?;
        }
        // 3. Dig to order, then produce and route in building and good order.
        production.work_left = digging.day(rules, place, land, day, &mut receipts, &mut ledger)?;
        let books = (&households, &mut monthly_make);
        feed_herds(
            rules,
            place,
            (day, degree_hours),
            &mut production,
            books,
            &mut ledger,
        )?;
        let into = (&mut receipts, &mut monthly_make.part, &mut boilers);
        raw_make(rules, place, land, day, &mut production, into, &mut ledger)?;
        // 4. Recipes may draw only from physical holdings, never today's receipts. The keeping recipes wait for the evening.
        work_recipes(
            rules,
            place,
            (day, degree_hours, Hour::Noon),
            &households,
            &mut production,
            &mut pantries,
            &mut receipts,
            &mut payday.credit,
            &mut monthly_make,
            &mut ledger,
            None,
        )?;
        food_made.day(day, &receipts.today_made)?;
        // 5. Age-zero receipts are committed as physical holdings.
        receipts.commit(rules, place, &mut monthly_make)?;
        // 6. Household consumption and building upkeep use the committed holdings. Between the homes' plates and their second helpings the
        // keeping recipes work what the homes left, with the day's remaining work (CK-792, CK-793).
        let mut keeper = |households: &Households,
                          place: &mut PlaceState,
                          make: &mut MonthMake,
                          ledger: &mut PlaceLedger,
                          on_plates: u128| {
            if !recipes::evening_due(rules, place, &production)? {
                return Ok(Vec::new());
            }
            let receipts = Receipts::with_food_and_caps(rules, place, households, caps.clone())
                .covering_homes(homes.on(day))
                .beside(&make.firewood);
            keep_in_the_evening(
                rules,
                place,
                (day, degree_hours),
                households,
                &mut production,
                &mut pantries,
                receipts,
                &mut payday.credit,
                make,
                ledger,
                &mut food_made,
                on_plates,
            )
        };
        let eaten = households.day(
            rules,
            place,
            &mut monthly_make,
            &mut ledger,
            (day, latitude_e4, degree_hours),
            &mut keeper,
        )?;
        // The loads of the day's meals first age with tomorrow's stock (CK-875).
        households.make_night_soil(rules, place, &eaten, &caps, &mut ledger)?;
        monthly_make.firewood.release_all(boilers.done_on(day));
        if day == date {
            let receipts = Receipts::with_food_and_caps(rules, place, &households, caps.clone());
            payday.close(rules, place, day, &mut monthly_make, &mut ledger, &receipts)?;
        }
    }
    let ledger = finished(ledger, rules, place, &pantries, &households)?;
    digging.hand_over(place);
    let starved = production.hand_over(rules, place);
    Ok(ReplayEnd {
        ledger,
        households,
        food_pay: monthly_make.part.pay,
        food_made,
        starved,
        date,
        degree_hours,
    })
}

/// Work the hour's recipes on what the place holds past what is spoken for. In the evening the fresh food is open to them.
#[expect(
    clippy::too_many_arguments,
    reason = "The recipes work on the day's own place, work, pantries and accounts."
)]
fn work_recipes(
    rules: &Rules,
    place: &mut PlaceState,
    (day, degree_hours, hour): (Date, u64, Hour),
    households: &Households,
    production: &mut Production,
    pantries: &mut Pantries,
    receipts: &mut Receipts,
    credit: &mut Credit,
    monthly_make: &mut MonthMake,
    ledger: &mut PlaceLedger,
    salting: Option<ck_sim::exact_ratio::ExactRatio>,
) -> Result<(), DataError> {
    let mut protection = protection_now(rules, place, day, degree_hours, households, monthly_make)?;
    if matches!(hour, Hour::Evening) {
        protection.open_fresh_food(rules)?;
    } else {
        credit.offer_clothes(rules, place, monthly_make, receipts, &mut protection)?;
    }
    RecipeDay {
        rules,
        production,
        pantries,
        receipts,
        credit,
        withdrawal: Withdrawal {
            place,
            monthly_make,
            protection: &mut protection,
            ledger,
        },
        salting,
    }
    .run(day, hour)
}

/// Work the keeping recipes on what the homes left, and put what they made in the stores. Returns what each building received. `on_plates` is
/// the salted meat that the homes have on their plates, in calories.
#[expect(
    clippy::too_many_arguments,
    reason = "The evening works on the day's own place, work, pantries and accounts."
)]
fn keep_in_the_evening(
    rules: &Rules,
    place: &mut PlaceState,
    (day, degree_hours): (Date, u64),
    households: &Households,
    production: &mut Production,
    pantries: &mut Pantries,
    mut receipts: Receipts,
    credit: &mut Credit,
    monthly_make: &mut MonthMake,
    ledger: &mut PlaceLedger,
    food_made: &mut FoodMade,
    on_plates: u128,
) -> Result<Vec<Vec<u64>>, DataError> {
    let salting =
        recipes::salting_room(rules, place, production, &receipts, households, on_plates)?;
    work_recipes(
        rules,
        place,
        (day, degree_hours, Hour::Evening),
        households,
        production,
        pantries,
        &mut receipts,
        credit,
        monthly_make,
        ledger,
        salting,
    )?;
    food_made.day(day, &receipts.today_made)?;
    // What the homes that own a building may share of it is what lies past the workers' part.
    let mut received = receipts.received()?;
    for (b, row) in received.iter_mut().enumerate() {
        for (g, units) in row.iter_mut().enumerate().filter(|(_, units)| **units > 0) {
            *units = units.saturating_sub(monthly_make.part.coming(b, g));
        }
    }
    receipts.commit(rules, place, monthly_make)?;
    Ok(received)
}

/// What is spoken for in the place as it stands, and what its pans leave of the homes' fuel. The wood for the pans' own fires is no part
/// of either.
fn protection_now(
    rules: &Rules,
    place: &mut PlaceState,
    day: Date,
    degree_hours: u64,
    households: &Households,
    make: &MonthMake,
) -> Result<Protection, DataError> {
    make.firewood.without(place, |place| {
        let mut protection = recipes::protection(rules, place, day, degree_hours, households)?;
        protection.floors =
            pans::floors(rules, place, &protection, make, degree_hours, households)?;
        Ok(protection)
    })
}

#[cfg(test)]
mod tests;
