//! The deterministic local historical part of opening stocks.

mod allocation;
mod calendar;
mod caps;
mod consumption;
mod digging;
mod food_pay;
mod herd;
mod losses;
mod make;
mod pans;
pub(crate) use pans::{seen_by, unclaimed, without_pans};
mod pantry;
mod payday;
mod production;
mod protection;
mod readiness;
mod receipts;
mod recipes;
mod salt_containers;
mod stage_a;
mod surplus;

use crate::{
    DataError, Date, LandCounts, PlaceState, Rules, daily_recipe::keeping::Hour, missing_data,
};
use ck_sim::{Canonical, exact_ratio::ExactRatio as Ratio};
use consumption::Households;
use digging::DiggingYear;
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

/// Version of the historical opening rules.
pub const OPENING_STOCKS_RULE_VERSION: u32 = 34;

/// Historical provenance in scenario place order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageAHandoff {
    /// The rules used to construct this handoff.
    pub rule_version: u32,
    /// Per-place gross production and surplus, in scenario order.
    pub places: Vec<StageAPlace>,
    /// The jobs with empty places and the shearing levels without a shearer, from the opening's final hands (CK-707).
    pub staffing: Vec<String>,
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
        self.staffing.encode(out)
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            rule_version: u32::decode(input)?,
            places: Vec::decode(input)?,
            staffing: Vec::decode(input)?,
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
    /// Physical units present before a per-place replay. Zero at Stage A.
    pub start_stock: Vec<u64>,
    /// All whole units emitted, including units subsequently lost.
    pub gross_produced: Vec<u64>,
    /// Whole units emitted during raw and herd production.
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
    fn new(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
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

    fn finish_checkpoint(&mut self, rules: &Rules, place: &PlaceState) -> Result<(), DataError> {
        self.end_stock = physical_stock(rules, place)?;
        for g in 0..rules.goods.len() {
            if crate::expedition::species_of(rules, g).is_some() {
                if self.start_stock[g] != self.end_stock[g] || self.gross_produced[g] != 0 {
                    return Err(error("Stage A changed structural herd stock"));
                }
                self.start_stock[g] = 0;
                self.end_stock[g] = 0;
            }
            if self.start_stock[g] != 0 {
                return Err(error("Stage A needs zero starting physical stock"));
            }
        }
        self.pantry_discarded_milli = std::mem::replace(
            &mut self.pantry_remaining_milli,
            vec![Ratio::ZERO; rules.goods.len()],
        );
        self.food_pantry_discarded_kcal = std::mem::replace(
            &mut self.food_pantry_remaining_kcal,
            vec![0; rules.goods.len()],
        );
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
                + i128::from(self.upkeep_opened[g]);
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

fn error(problem: &str) -> DataError {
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
/// storage, spoilage and monthly pay. All historical bookkeeping is private to this call.
///
/// # Errors
/// Returns a data error for invalid calendar, goods, staffing, storage or
/// arithmetic, or failure of physical conservation.
pub fn replay_place(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    start: Date,
) -> Result<PlaceLedger, DataError> {
    Ok(replay_place_inner(rules, place, land, start)?.ledger)
}

struct ReplayEnd {
    ledger: PlaceLedger,
    households: Households,
    food_pay: FoodPay,
    date: Date,
    degree_hours: u64,
}

fn replay_place_inner(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    start: Date,
) -> Result<ReplayEnd, DataError> {
    let window = calendar::window(start)?;
    let mut ledger = PlaceLedger::new(rules, place)?;
    let mut production = Production::new(rules, place, window[0])?;
    let mut monthly_make = MonthMake::new(rules, place);
    let mut payday = Payday::new(rules, place);
    let mut digging = DiggingYear::new(rules, place)?;
    let climate = climate_degree_hours(place, start, &window)?;
    let date = *window
        .last()
        .ok_or_else(|| error("empty historical replay window"))?;
    let degree_hours = *climate
        .last()
        .ok_or_else(|| error("empty historical climate"))?;
    let mut pantries = Pantries::default();
    let mut households = Households::new(rules, place);
    let caps = std::rc::Rc::new(caps::CapTable::default());
    let homes = HomeDay::new(rules, place, land, window[0], start)?;
    let mut boilers = SaltContainers::new(rules, place, &window)?;
    for (day, degree_hours) in window.into_iter().zip(climate) {
        // 1. Advance old physical holdings before any new units can arrive.
        losses::spoil(
            rules,
            place,
            &mut monthly_make.kept,
            &mut ledger,
            &mut pantries,
            &caps,
        )?;
        households.spoil_food(rules, &mut ledger)?;
        let mut receipts = Receipts::with_food_and_caps(rules, place, &households, caps.clone())
            .covering_homes(homes.on(day));
        // 2. Close the previous month's fleece, pay the share of what was made from what is kept, then clear both.
        if day.day == 1 {
            production.advance_month(rules, day)?;
            payday.pay(rules, place, day, &mut monthly_make, &mut ledger, &receipts)?;
        }
        // 3. Dig to order, then produce and route in building and good order.
        production.work_left = digging.day(rules, place, land, day, &mut receipts, &mut ledger)?;
        for (b, building) in place.buildings.iter().enumerate() {
            let output = production.day(rules, building, land, b, day)?;
            for (g, amount) in output
                .into_iter()
                .enumerate()
                .filter(|(_, amount)| *amount > 0)
            {
                add(&mut ledger.gross_produced[g], amount)?;
                add(&mut ledger.gross_raw[g], amount)?;
                let dropped = receipts.route_cut(rules, place, b, (g, amount), &mut boilers)?;
                add(&mut ledger.overflow_loss[g], dropped)?;
            }
        }
        // 4. Recipes may draw only from physical holdings, never today's receipts. The keeping recipes wait for the evening.
        let mut protection =
            protection_now(rules, place, day, degree_hours, &households, &monthly_make)?;
        RecipeDay {
            rules,
            production: &mut production,
            pantries: &mut pantries,
            receipts: &mut receipts,
            withdrawal: Withdrawal {
                place,
                monthly_make: &mut monthly_make,
                protection: &mut protection,
                ledger: &mut ledger,
            },
        }
        .run(day, Hour::Noon)?;
        // 5. Age-zero receipts are committed as physical holdings.
        receipts.commit(rules, place, &mut monthly_make)?;
        // 6. Household consumption and building upkeep use the committed holdings.
        households.day(
            rules,
            place,
            &mut monthly_make,
            &mut ledger,
            day,
            degree_hours,
        )?;
        // 7. The keeping recipes work what the homes left, with the day's remaining work (CK-792).
        if recipes::evening_due(rules, place, &production)? {
            let receipts = Receipts::with_food_and_caps(rules, place, &households, caps.clone())
                .covering_homes(homes.on(day));
            keep_in_the_evening(
                rules,
                place,
                (day, degree_hours),
                &households,
                &mut production,
                &mut pantries,
                receipts,
                &mut monthly_make,
                &mut ledger,
            )?;
        }
    }
    ledger.pantry_remaining_milli = pantries.remaining(rules.goods.len());
    ledger.food_pantry_remaining_kcal = households.remaining_food(rules.goods.len())?;
    ledger.finish(rules, place)?;
    digging.hand_over(place);
    production.hand_over(place);
    Ok(ReplayEnd {
        ledger,
        households,
        food_pay: payday.food,
        date,
        degree_hours,
    })
}

/// Work the keeping recipes on what the homes left, and put what they made in the stores, where the next day finds it.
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
    monthly_make: &mut MonthMake,
    ledger: &mut PlaceLedger,
) -> Result<(), DataError> {
    let mut protection = protection_now(rules, place, day, degree_hours, households, monthly_make)?;
    protection.open_fresh_food(rules)?;
    RecipeDay {
        rules,
        production,
        pantries,
        receipts: &mut receipts,
        withdrawal: Withdrawal {
            place: &mut *place,
            monthly_make: &mut *monthly_make,
            protection: &mut protection,
            ledger,
        },
    }
    .run(day, Hour::Evening)?;
    receipts.commit(rules, place, monthly_make)
}

/// What is spoken for in the place as it stands, and what its pans leave of the homes' fuel.
fn protection_now(
    rules: &Rules,
    place: &PlaceState,
    day: Date,
    degree_hours: u64,
    households: &Households,
    make: &MonthMake,
) -> Result<Protection, DataError> {
    let mut protection = recipes::protection(rules, place, day, degree_hours, households)?;
    protection.floors = pans::floors(rules, place, &protection, make, degree_hours, households)?;
    Ok(protection)
}

#[cfg(test)]
mod tests;
