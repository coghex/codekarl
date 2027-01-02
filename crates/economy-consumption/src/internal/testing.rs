//! The part of `ck_economy::internal::testing` that came here with its modules, and the rest of it.

pub use crate::clothing::draw;
pub use crate::daily_stage::morning_planning::plan_place_morning;
pub use crate::daily_stage::morning_planning::plan_place_morning_at;
pub use crate::food_draw::butcher_emergency;
pub use crate::food_lots::PlaceFood;
pub use crate::food_plan::home::kept_at;
pub use crate::food_targets::pop_target_units;
pub use crate::food_targets::projected_buy_units;
pub use crate::food_targets::projected_pop_order_units;
pub use crate::fuel::draw_and_burn;
pub use crate::fuel::fuel_daily_need;
pub use crate::home_goods::HomeParts;
pub use crate::moved_workers::fill_local_hiring;
pub use crate::moved_workers::move_open_positions_with_floors;
pub use crate::rent_collection::collect_monthly_rent;
pub use crate::storehouse_payments::charge_storehouse_fees;
pub use crate::storehouse_payments::pay_storehouse_fee;
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::daily_ledger::Segment;
use ck_economy::{
    DailyConsumptionLedger, DataError, Method, PlaceProductionLedger, PlaceState, Rules,
};
pub use ck_economy_production::internal::testing::*;
use ck_sim::Date;
use std::collections::BTreeMap;

/// The animals of each species that a building's morning plan slaughters.
#[must_use]
pub fn slaughtered(plan: &crate::daily_stage::morning_planning::BuildingMorning) -> &[u64] {
    &plan.slaughtered
}

/// The output that a building's morning plan expects from its stock, by method and good.
pub fn stock_nominal(
    plan: &mut crate::daily_stage::morning_planning::BuildingMorning,
) -> &mut BTreeMap<u32, BTreeMap<String, ck_economy::fractions::Fraction>> {
    &mut plan.stock_nominal
}

/// Shared unit-level food-energy subchecks called by `ledger_holds_and_noon`.
pub mod food_energy_checks {
    pub use ck_economy::internal::testing::food_energy_checks::*;

    /// Runs the shared CK-518 opened-and-pantry household meal check.
    pub fn ck518_household_meal_opens_and_consumes_proportional_age() {
        crate::food_energy::test_checks::ck518_household_meal_opens_and_consumes_proportional_age();
    }

    /// Runs the shared profiled-meal proportional unassigned-food check.
    pub fn profiled_meal_uses_unassigned_food_in_proportion() {
        crate::food_energy::test_checks::profiled_meal_uses_unassigned_food_in_proportion();
    }

    /// Runs the shared CK-462 opened-and-pantry food count check.
    pub fn ck462_food_use_counts_opened_and_pantry_kcal_in_thousandths() {
        crate::food_energy::test_checks::ck462_food_use_counts_opened_and_pantry_kcal_in_thousandths();
    }

    /// Runs the shared salt-iodine noon credit check.
    pub fn noon_credits_iodine_from_held_salt() {
        crate::food_energy::test_checks::noon_credits_iodine_from_held_salt();
    }

    /// Runs the shared opening-price cheapest-kcal minimum month check.
    pub fn minimum_month_uses_the_cheapest_kcal_at_opening_prices() {
        crate::food_energy::test_checks::minimum_month_uses_the_cheapest_kcal_at_opening_prices();
    }
}

/// Staffed due days for a level's boat wear calculation.
///
/// # Errors
/// Returns an error if boat wear data on the rule or level is invalid.
pub fn boat_wear_due_days(
    rules: &Rules,
    method: &Method,
    record: &ck_economy::LevelRecord,
) -> Result<Option<ck_sim::exact_ratio::ExactRatio>, DataError> {
    crate::boat_wear::due_days(rules, method, record)
}

/// Fuel reserve floor in thousandths of a load for each home of `place`.
///
/// # Errors
/// Returns an error if fuel or climate state does not fit the rules.
pub fn fuel_floors(
    rules: &Rules,
    place: &PlaceState,
    quality: &ck_economy::FarmlandQuality,
    date: Date,
) -> Result<Vec<u128>, DataError> {
    crate::fuel::floor::floors(rules, place, quality, date)
}

/// Works pending evening keeping rows on one place and returns its `segment`.
///
/// # Errors
/// Returns an error if the rows or state do not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "Forwards the keeping-work phase inputs to evening_keeping::work_place."
)]
pub fn evening_work_place_segment(
    rules: &Rules,
    place: &mut PlaceState,
    book: &ck_economy::contracts::ContractBook,
    prices: &[u64],
    date: Date,
    rows: &[EveningWork],
    opening: Vec<u64>,
    on_plates: u128,
) -> Result<Segment, DataError> {
    crate::evening_keeping::work_place(rules, place, book, prices, date, rows, opening, on_plates)
        .map(|kept| kept.segment)
}

/// Draws household food up to `target` kcal directly into one place state.
#[expect(
    clippy::too_many_arguments,
    reason = "Forwards the food-draw arguments for place-level tests."
)]
pub fn draw_kcal_in_place(
    rules: &Rules,
    next: &mut PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    remaining_allowances: &mut [Vec<u64>],
    target: u128,
    prices: &[u64],
    locks: &PlaceEstateLocks,
) -> Option<()> {
    crate::food_energy::draws_intake_and_targets::draw_kcal_in_place(
        rules,
        next,
        pop,
        owners,
        remaining_allowances,
        target,
        prices,
        locks,
    )
}

/// Constructs an outside-of-pass `TestOwnerTurn` for tests.
#[must_use]
pub fn owner_turn_outside() -> crate::owner_turn::TestOwnerTurn<'static> {
    crate::owner_turn::TestOwnerTurn(crate::owner_turn::OwnerTurn::outside())
}

/// Runs one noon feeding step with caller-supplied opening prices.
#[expect(
    clippy::too_many_arguments,
    reason = "Forwards the noon feeding arguments directly for place-level tests."
)]
pub fn feed_noon_at_prices(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    ahead: &crate::food_energy::food_ahead::FoodAhead,
    latitude_e4: i32,
    month: u8,
    ledger: &mut DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[ck_economy::internal::consumption::state_records::culture::CultureGood]>,
    locks: &PlaceEstateLocks,
    turn: &mut crate::owner_turn::TestOwnerTurn<'_>,
) -> Option<crate::food_energy::meals_and_nutrients::NoonMeal> {
    crate::food_energy::meals_and_nutrients::feed_noon_at_prices(
        rules,
        place,
        pop,
        owners,
        allowances,
        ahead,
        latitude_e4,
        month,
        ledger,
        prices,
        culture,
        locks,
        &mut turn.0,
    )
}

/// Liquidates a building whose owners cannot pay its wages, in a place where estates hold nothing.
///
/// # Errors
/// Returns an error for stock or employment that does not fit the rules.
pub fn liquidate_insolvent(
    rules: &Rules,
    place: &mut PlaceState,
    debtor: usize,
    quality: &ck_economy::FarmlandQuality,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    crate::liquidation_payday::liquidate_insolvent(rules, place, debtor, quality, ledger)
}

/// Takes the units of these parts off what a home holds, and leaves their age.
///
/// # Errors
/// Returns an error for a home that holds too little.
pub fn leave_parts(
    parts: &HomeParts,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
) -> Result<(), DataError> {
    parts.leave(place, pop, good)
}

/// The lots of food in a place's buildings by household.
///
/// # Errors
/// Returns an error for stock that does not fit the rules.
pub fn divide_lots(
    rules: &Rules,
    supply: &PlaceState,
    prices: &[u64],
) -> Result<ck_economy::internal::consumption::state_records::food::FoodLots, DataError> {
    crate::food_lots::divide_lots(rules, supply, prices)
}

/// All the cargo that comes to a home within its view.
#[must_use]
pub fn cargo_ahead(ahead: &crate::food_energy::food_ahead::FoodAhead) -> u128 {
    ahead.test_cargo()
}
