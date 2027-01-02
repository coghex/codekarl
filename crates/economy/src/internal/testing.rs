//! What only the tests of the crates above this one need of its private parts. It is in no production build.

pub use crate::budget::building_plan;
pub use crate::budget::orders_with_views;
pub use crate::budget::{Destination, Want};
pub use crate::clothing::draw;
pub use crate::contracts::{CloseoutHost, SettlementHost};
pub use crate::daily_production::HoldSplit;
pub use crate::daily_production::holds_debits_and_attendance::sample_attendance;
pub use crate::daily_recipe::plan_morning;
pub use crate::daily_stage::morning_planning::plan_place_morning;
pub use crate::daily_stage::morning_planning::plan_place_morning_at;
pub use crate::food_draw::butcher_emergency;
pub use crate::food_lots::PlaceFood;
pub use crate::food_plan::home::{Kept, kept_at};
pub use crate::food_targets::pop_target_units;
pub use crate::food_targets::projected_buy_units;
pub use crate::food_targets::projected_pop_order_units;
pub use crate::fuel::draw_and_burn;
pub use crate::fuel::fuel_daily_need;
pub use crate::home_goods::HomeParts;
pub use crate::local_employment::assign_job;
pub use crate::local_employment::fill_local_hiring;
pub use crate::market::OwnSupplyLimits;
pub use crate::market::opening_and_dispatch::run_noon_market_traced;
pub use crate::market::prices_and_days::{ParticipantKind, PlacePool};
pub use crate::market::testing::{
    Deal, Given, NoonFlow, NoonGroup, NoonOutcome, NoonPlace, NoonPlan, NoonValuation, NoonVisit,
    Paid, Wish, noon_visits,
};
pub use crate::market_orders::daily_market_orders;
pub use crate::market_prices::update_daily_prices;
pub use crate::method_rules::ordinary_places_per_level;
pub use crate::recruitment::move_open_positions_with_floors;
pub use crate::rent_collection::collect_monthly_rent;
pub use crate::storehouse_payments::charge_storehouse_fees;
pub use crate::storehouse_payments::pay_storehouse_fee;
pub use crate::supper_state::{
    has_pending_supper as supper_has_pending, set_supper_last_completed, supper_pending_keeping,
    supper_pending_prices,
};
pub use crate::supply::{
    annual_targets as supply_annual_targets, cached_plan, plan_stock as supply_plan_stock,
};
pub use crate::swap::run_daily_swaps;
pub use crate::swap::run_noon_exchange;
pub use crate::swap::run_noon_exchange_with_locks;
pub use crate::trade_data::expedition::ratio;
pub use crate::wage_offers::commit_wage_offers;
pub use crate::wage_payments::pay_committed_wages;
pub use crate::workers_part::TestTheirs;

use std::collections::BTreeMap;

use crate::{
    BuildingState, BuildingType, CounterBuckets, DailyConsumptionLedger, DailyMarketOrders,
    DataError, Date, EconomyState, Method, PlaceProductionLedger, PlaceState, PopMarketOrders,
    PopState, Rules, TasteSnapshot,
    contracts::{PlaceAssetStage, PlaceEstateLocks},
    daily_ledger::Segment,
    food_plan::alms::AlmsDay,
};

/// Applies one day of price drift to a place, and saves the orders it was worked out from.
///
/// # Errors
/// Returns an error for prices or orders that do not fit the place or the goods.
pub fn apply_daily_price_step(
    rules: &Rules,
    place: &mut PlaceState,
    sparse: bool,
    orders: DailyMarketOrders,
    pop_orders: Vec<PopMarketOrders>,
) -> Result<(), DataError> {
    crate::market_prices::apply_daily_price_step(rules, place, sparse, orders, pop_orders)
}

/// The day's orders of a place, and those of each of its pops.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn daily_market_orders_with_pop_orders(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    taste: Option<&TasteSnapshot<'_>>,
    locks: Option<&PlaceEstateLocks>,
) -> Result<(DailyMarketOrders, Vec<PopMarketOrders>), DataError> {
    crate::market_orders::daily_market_orders_with_pop_orders(rules, place, supply, taste, locks)
}

/// Routes what a building's store cannot hold, and records what was received.
///
/// # Errors
/// Returns an error for stock or counters that do not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "It passes on the arguments of the settlement it opens."
)]
pub fn settle_overflow_tracked(
    rules: &Rules,
    alms: &AlmsDay,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    source_building: usize,
    good_index: usize,
    contributions: &[(Option<usize>, u64)],
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
    record_food: bool,
) -> Result<(), DataError> {
    crate::overflow_settlement::settle_overflow_tracked(
        rules,
        alms,
        pops,
        buildings,
        source_building,
        good_index,
        contributions,
        place_counters,
        ledger,
        record_food,
    )
}

/// Whether a pop may take a position of this kind at the posted wage.
#[must_use]
pub fn source_can_fill(source: &PopState, position_kind: &str, posted: u64, wage: u64) -> bool {
    crate::recruitment::source_can_fill(source, position_kind, posted, wage)
}

/// What a worker of a pop earns on average.
///
/// # Errors
/// Returns an error for jobs that do not fit the rules.
pub fn pop_wage_per_head(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<u64, DataError> {
    crate::wage_payments::pop_wage_per_head(rules, place, pop_index)
}

/// What all places hold of each good.
///
/// # Errors
/// Returns an error for stock that does not fit the goods.
pub fn total_state_stored_goods(
    rules: &Rules,
    state: &EconomyState,
) -> Result<Vec<u64>, DataError> {
    crate::stock_ledger::total_state_stored_goods(rules, state)
}

/// The animals that each pop wants for each building, with those it wants for its status.
///
/// # Errors
/// Returns an error for herds that do not fit the rules.
pub fn herd_wants_with_status(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
) -> Result<Vec<Vec<Vec<u64>>>, DataError> {
    crate::herd_capacity::herd_wants_with_status(rules, place, locks)
}

/// The units of a good that the noon market's orders fund for one pop, for the work of one building, where no culture is known.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn funded_building_input(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    pop: usize,
    building: usize,
    good: usize,
) -> Result<u128, DataError> {
    let wanted = Destination::BuildingInput { building, good };
    let snapshot = crate::swap::PlaceMarketSnapshot::new(rules, place, None, locks)?;
    Ok(snapshot.funded_orders()[pop]
        .iter()
        .filter(|row| row.destination == wanted)
        .map(|row| row.funded)
        .sum())
}

/// What a household keeps of the comfort that a good belongs to, where no culture is known: nothing for a good of no comfort.
///
/// # Errors
/// Returns an error for a pop that does not fit the rules.
pub fn comfort_store(
    rules: &Rules,
    pop: &PopState,
    prices_milli: &[u64],
    good: usize,
) -> Result<Option<u128>, DataError> {
    let groups = crate::comfort_groups::comfort_groups(rules, pop, None, prices_milli)?;
    Ok(crate::comfort_groups::group_of(&groups, good).map(|group| group.store))
}

/// Holds supper as a step of its own.
///
/// # Errors
/// Returns an error for a state that does not fit the rules or has no noon before it.
#[expect(
    clippy::too_many_arguments,
    reason = "It passes on the arguments of the meal it opens."
)]
pub fn run_supper_phase(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<Segment>>,
    contract_stages: Option<Vec<PlaceAssetStage>>,
    parallel: bool,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    crate::daily_consumption::run_supper_phase(
        rules,
        state,
        date,
        prices,
        degree_hours,
        latitudes,
        shelter,
        segments,
        contract_stages,
        parallel,
    )
}

/// Runs the noon contract stage cleanly by value and returns remaining stage allowances.
///
/// # Errors
/// Returns an error if contract execution or stock state is invalid.
#[expect(
    clippy::type_complexity,
    reason = "Returns tuple of state, segments, and optional stage allowances."
)]
pub fn run_noon_stage_owned(
    rules: &Rules,
    state: EconomyState,
    today: Date,
    nearby: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<(EconomyState, Vec<Segment>, Option<Vec<PlaceAssetStage>>), DataError> {
    crate::contracts::run_noon_stage_owned(rules, state, today, nearby, now)
}

/// Returns the number of scheduled periods paid on `schedule`.
#[must_use]
pub const fn schedule_paid(schedule: &crate::contracts::Schedule) -> u32 {
    schedule.test_paid()
}

/// Checks the fractions of output that a building carries over.
///
/// # Errors
/// Returns what is wrong with them.
pub fn check_production_carries(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    name: &str,
) -> Result<(), String> {
    crate::production_validation::check_production_carries(rules, definition, building, name)
}

/// The goods of a method's yearly output that serve as tools.
#[must_use]
pub fn tools_goods(rules: &Rules, method: &Method) -> Vec<usize> {
    crate::upkeep::tools_goods(rules, method)
}

/// The units of its own good that an ordinary building's store would take now.
///
/// # Errors
/// Returns an error for a store that does not fit the rules.
pub fn own_make_room(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    crate::stock_receipts::own_make_room(rules, building, good)
}

/// Lets each household supply its own buildings before the market, with nothing held by a contract.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn supply_own_buildings(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
) -> Result<(), DataError> {
    let locks = PlaceEstateLocks::default();
    crate::market::supply_own_buildings(rules, place, prices, &locks, None, None).map(|_| ())
}

/// The ordinary jobs, or else the managers' ones, that so many of a pop's hands are counted in, by building.
#[must_use]
pub fn hand_buildings(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    count: u64,
) -> Vec<(u32, u64)> {
    crate::trade_data::hand_buildings(rules, place, pop, count)
}

/// What a building keeps of each good for its next month when its owners are paid.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub fn month_at_payday(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    prices: &[u64],
    stock: &[u64],
) -> Result<Vec<u64>, DataError> {
    crate::supply::reserve::month_at_payday(rules, building, year, prices, stock)
}

/// Whether people who are away are still set apart for a step that did not end.
#[must_use]
pub fn has_staged_away(place: &PlaceState) -> bool {
    !place.trade.staged_away.is_empty()
}

/// Sets the condition of a building's herd.
pub fn set_herd_condition(
    building: &mut BuildingState,
    species: usize,
    condition: crate::herd_condition::Condition,
) {
    building.recipe_state.conditions.set(species, condition);
}

/// The part of a unit of a good that has spoiled of the fees in a building's store.
#[must_use]
pub fn fee_spoilage(building: &BuildingState, good: u32) -> u128 {
    building.recipe_state.fee_spoilage.get(good)
}

/// Sets the part of a unit of a good that has spoiled of the fees in a building's store.
pub fn set_fee_spoilage(building: &mut BuildingState, good: u32, part: u128) {
    building.recipe_state.fee_spoilage.set(good, part);
}

/// Puts animals that arrive into a building's herd.
///
/// # Errors
/// Returns an error when a count overflows.
pub fn put_heads(
    rules: &Rules,
    building: &mut BuildingState,
    species: usize,
    arriving: crate::herd_condition::HerdTransfer,
) -> Result<(), DataError> {
    building.put_heads(rules, species, arriving).map(|_| ())
}

/// The animals of each species that a building's morning plan slaughters.
#[must_use]
pub fn slaughtered(plan: &crate::daily_stage::morning_planning::BuildingMorning) -> &[u64] {
    &plan.slaughtered
}

/// The output that a building's morning plan expects from its stock, by method and good.
pub fn stock_nominal(
    plan: &mut crate::daily_stage::morning_planning::BuildingMorning,
) -> &mut BTreeMap<u32, BTreeMap<String, crate::fractions::Fraction>> {
    &mut plan.stock_nominal
}

/// The places that a job may still fill this month.
#[must_use]
pub fn places_left(budget: &crate::local_employment::JobBudget) -> u64 {
    budget.remaining
}

/// The goods that were paid in a deal of the noon market, with their units.
#[must_use]
pub fn fill_payment(fill: &crate::market::MarketFill) -> &[(usize, u64)] {
    &fill.payment
}

/// The price of a deal of the noon market, in thousandths.
#[must_use]
pub const fn fill_price(fill: &crate::market::MarketFill) -> u128 {
    fill.price_milli
}

/// The staffed days since a level's boat was last paid for.
#[must_use]
pub fn boat_wear_days(record: &crate::LevelRecord) -> ck_sim::exact_ratio::ExactRatio {
    record.boat_wear.days.clone()
}

/// Sets the staffed days since a level's boat was last paid for.
pub fn set_boat_wear_days(record: &mut crate::LevelRecord, days: ck_sim::exact_ratio::ExactRatio) {
    record.boat_wear.days = days;
}

/// The ages of what a building has opened.
#[must_use]
pub fn pantry_ages(building: &BuildingState) -> &crate::spoilage::Ages {
    &building.recipe_state.pantry_spoilage
}

/// Sets the age of a good that a building has opened.
pub fn set_pantry_age(building: &mut BuildingState, good: u32, age: u128) {
    building.recipe_state.pantry_spoilage.set(good, age);
}

/// Gives the workers of a building a share of a main input that lies opened in it.
pub fn set_opened_share(
    building: &mut BuildingState,
    good: u32,
    share: crate::daily_rounding::MonthlyRound,
) {
    building.recipe_state.to_order.theirs.insert(good, share);
}

/// Has the look of a building find no fuel to spare.
pub fn refuse_look_fuel(building: &mut BuildingState) {
    building.recipe_state.look_fuel = crate::fuel::LookFuel::Refused;
}

// CK-924 whole-day test seams (kept separated from CK-923 items above).

pub use crate::evening_keeping::EveningWork;

/// Shared unit-level food-energy subchecks called by `ledger_holds_and_noon`.
pub mod food_energy_checks {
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

    /// Runs the shared expired-bucket history replacement and roundtrip check.
    pub fn history_replaces_one_expired_bucket_and_roundtrips() {
        crate::food_energy::test_checks::history_replaces_one_expired_bucket_and_roundtrips();
    }

    /// Runs the shared opening-price cheapest-kcal minimum month check.
    pub fn minimum_month_uses_the_cheapest_kcal_at_opening_prices() {
        crate::food_energy::test_checks::minimum_month_uses_the_cheapest_kcal_at_opening_prices();
    }

    /// Runs the shared removed hunger/necessities field refusal check.
    pub fn food_data_refuses_the_removed_hunger_and_necessities_fields() {
        crate::food_energy::test_checks::food_data_refuses_the_removed_hunger_and_necessities_fields();
    }
}

/// Shared supply fixture for daily price and owner-draw tests.
#[must_use]
pub fn survival_draw_fixture() -> (Rules, PlaceState, usize, usize) {
    crate::supply::survival_draw_fixture()
}

/// Computes budgeted household orders with food for one place at `prices`.
///
/// # Errors
/// Returns an error if the place state does not fit the rules.
pub fn budget_orders(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
) -> Result<Vec<Vec<Want>>, DataError> {
    crate::budget::test_orders(rules, place, prices)
}

/// Plans one grouped recipe against mutable `stock` and `pantry` balances.
///
/// # Errors
/// Returns an error if the building or group balances overflow.
pub fn supply_group_plan(
    rules: &Rules,
    building: &BuildingState,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [ck_sim::exact_ratio::ExactRatio],
    group: &crate::supply::group::Group,
) -> Result<(), DataError> {
    crate::supply::group::test_plan(rules, building, prices, stock, pantry, group)
}

/// Asks `fuel::after_homes::answer` for spare home fuels and tallow for `place.buildings[index]`.
///
/// # Errors
/// Returns an error if the building, estate locks, or fuel state are invalid.
pub fn after_homes_answer(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
) -> Result<Option<crate::fuel::after_homes::MorningSpare>, DataError> {
    crate::fuel::after_homes::answer(rules, place, index, locks, year, prices)
}

/// Runs `market::supply_own_buildings` and returns `(spare_by_building_pop_good, kept_cover)`.
///
/// # Errors
/// Returns an error if own-supply settlement fails.
#[expect(
    clippy::type_complexity,
    reason = "Returns BuildingParts spare tensor and cover map directly."
)]
pub fn supply_own_buildings_parts(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    locks: &PlaceEstateLocks,
    taste: Option<&TasteSnapshot<'_>>,
    lots: Option<crate::food_lots::FoodLots>,
) -> Result<(Vec<Vec<Vec<u128>>>, BTreeMap<(usize, usize), u128>), DataError> {
    let parts = crate::market::supply_own_buildings(rules, place, prices, locks, taste, lots)?;
    Ok((parts.spare, parts.cover))
}

/// Staffed due days for a level's boat wear calculation.
///
/// # Errors
/// Returns an error if boat wear data on the rule or level is invalid.
pub fn boat_wear_due_days(
    rules: &Rules,
    method: &Method,
    record: &crate::LevelRecord,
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
    quality: &crate::FarmlandQuality,
    date: Date,
) -> Result<Vec<u128>, DataError> {
    crate::fuel::floor::floors(rules, place, quality, date)
}

/// Decodes a saved `RecipeFraction` into an exact ratio.
///
/// # Errors
/// Returns an error if the stored fraction is invalid.
pub fn fraction_value(
    value: Option<&crate::RecipeFraction>,
) -> Result<ck_sim::exact_ratio::ExactRatio, DataError> {
    crate::recipe::fraction_value(value)
}

/// Validates carried production fractions when method levels change.
///
/// # Errors
/// Returns an error if level dimensions or pools do not fit the rules.
pub fn validate_carries_across_levels(
    rules: &Rules,
    building: &mut BuildingState,
    definition: &BuildingType,
    old_levels: &[u32],
    levels: &[u32],
) -> Result<(), DataError> {
    crate::structural_losses::validate_carries_across_levels(
        rules, building, definition, old_levels, levels,
    )
}

/// Mutates the `building` field of a pending `EveningWork` row for invalid-save tests.
pub fn evening_work_set_building(row: &mut EveningWork, building: u32) {
    row.test_set_building(building);
}

/// Mutates the `level` field of a pending `EveningWork` row for invalid-save tests.
pub fn evening_work_set_level(row: &mut EveningWork, level: u32) {
    row.test_set_level(level);
}

/// Mutates the `factor_pm` field of a pending `EveningWork` row for invalid-save tests.
pub fn evening_work_set_factor_pm(row: &mut EveningWork, factor_pm: u16) {
    row.test_set_factor_pm(factor_pm);
}

/// Sets the `tools` field of a pending `EveningWork` row from a `Fraction` for invalid-save tests.
#[must_use]
pub fn evening_work_set_tools(
    row: &mut EveningWork,
    value: &crate::fractions::Fraction,
) -> Option<()> {
    row.test_set_tools(value)
}

/// Constructs a ratio `Fraction` directly for tests.
#[must_use]
pub fn fraction_ratio(numerator: u128, denominator: u128) -> crate::fractions::Fraction {
    crate::fractions::Fraction::ratio(numerator, denominator)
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
    book: &crate::contracts::ContractBook,
    prices: &[u64],
    date: Date,
    rows: &[EveningWork],
    opening: Vec<u64>,
    on_plates: u128,
) -> Result<Segment, DataError> {
    crate::evening_keeping::work_place(rules, place, book, prices, date, rows, opening, on_plates)
        .map(|kept| kept.segment)
}

/// Returns the workers'-part remaining wage balances of a building, if any home holds a claim there.
///
/// # Errors
/// Returns an error if the building ownership state is invalid.
pub fn workers_part_crew_balances(
    place: &PlaceState,
    index: usize,
    date: Date,
) -> Result<Option<Vec<u64>>, DataError> {
    Ok(crate::workers_part::Crew::of(place, index, date)?.map(|crew| crew.balances))
}

/// Forwards `crate::daily_recipe::MorningPlan::consume_shared` for tests.
///
/// # Errors
/// Returns an error if recipe debits or splits overflow.
pub fn morning_plan_consume_shared(
    plan: &crate::daily_recipe::MorningPlan,
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    splits: &[HoldSplit],
    estate: &[HoldSplit],
) -> Result<(Vec<u64>, TestTheirs), DataError> {
    let (opened, theirs) = plan.consume_shared(rules, definition, building, splits, estate)?;
    Ok((opened, TestTheirs(theirs)))
}

/// Forwards `crate::workers_part::growth` for tests.
///
/// # Errors
/// Returns an error if growth calculation overflows.
pub fn workers_part_growth(
    rules: &Rules,
    definition: &BuildingType,
    made_milli: &[u64],
    theirs: &TestTheirs,
) -> Result<BTreeMap<u32, u64>, DataError> {
    crate::workers_part::growth(rules, definition, made_milli, &theirs.0)
}

/// Takes and clears `building.recipe_state.to_order.finished` for tests.
pub fn take_to_order_finished(building: &mut BuildingState) -> BTreeMap<u32, u64> {
    building.recipe_state.to_order.test_take_finished()
}

/// Returns the level and per-good spread parameters of a water method, if any.
#[must_use]
pub fn water_spreads(method: &str) -> Option<(u16, u16)> {
    crate::water::spreads(method)
}

/// Resets and disables a place's supply plan cache for cold-oracle comparison tests.
pub fn disable_supply_cache(cache: &mut crate::supply::Cache) {
    cache.test_reset_disabled();
}

/// Debits units from a storehouse communal or pop account.
///
/// # Errors
/// Returns an error if the storehouse accounts are missing or insufficient.
pub fn debit_storehouse(
    building: &mut BuildingState,
    pop_index: Option<usize>,
    good_index: usize,
    amount: u64,
) -> Result<(), DataError> {
    crate::food_draw::debit_storehouse(building, pop_index, good_index, amount)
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
    crate::food_energy::draw_kcal_in_place(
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
    crate::owner_turn::TestOwnerTurn(crate::OwnerTurn::outside())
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
    ahead: &crate::food_energy::FoodAhead,
    latitude_e4: i32,
    month: u8,
    ledger: &mut DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &PlaceEstateLocks,
    turn: &mut crate::owner_turn::TestOwnerTurn<'_>,
) -> Option<crate::food_energy::NoonMeal> {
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

/// Whether `building`'s stored `look_fuel` state is `NotAsked`.
#[must_use]
pub fn look_fuel_is_not_asked(building: &BuildingState) -> bool {
    building.recipe_state.look_fuel == crate::fuel::after_homes::LookFuel::NotAsked
}

/// Sets `building.recipe_state.church_light` for two-pass soap tests.
pub fn set_recipe_church_light(building: &mut BuildingState, value: u64) {
    building.recipe_state.church_light = value;
}

/// Returns the remaining tallow allowance left on a morning plan, if any.
#[must_use]
pub fn morning_plan_spare_tallow_left(plan: &crate::daily_recipe::MorningPlan) -> Option<u64> {
    plan.spare_tallow.map(|allowance| allowance.left)
}

/// Copies the remaining `spare_fuel` and `spare_tallow` allowances from a morning plan onto `building`.
pub fn carry_spares_from_morning_plan(
    building: &mut BuildingState,
    plan: &crate::daily_recipe::MorningPlan,
) {
    building
        .recipe_state
        .spare_fuel
        .clone_from(&plan.spare_fuel);
    building.recipe_state.spare_tallow = plan.spare_tallow;
}

/// Whether `building.recipe_state.spare_tallow` is `Some`.
#[must_use]
pub fn has_spare_tallow(building: &BuildingState) -> bool {
    building.recipe_state.spare_tallow.is_some()
}

/// Returns the agreed `price_milli` field of a [`crate::market::MarketFill`].
#[must_use]
pub const fn fill_price_milli(fill: &crate::market::MarketFill) -> u128 {
    fill.price_milli
}

/// Computes remaining salting room in pounds as an exact ratio, if salted meat is in `rules`.
///
/// # Errors
/// Returns an error if the stored holds do not fit the rules.
pub fn salting_room(
    rules: &Rules,
    place: &PlaceState,
    orders: u128,
    locks: &PlaceEstateLocks,
    on_plates: u128,
) -> Result<Option<ck_sim::exact_ratio::ExactRatio>, DataError> {
    crate::salting::room(rules, place, orders, locks, on_plates)
}

/// Whether the preferred recipe of a supply `Group` has one `Input::Good(good)` requirement.
#[must_use]
pub fn supply_group_preferred_is_single_good(
    group: &crate::supply::group::Group,
    good: usize,
) -> bool {
    matches!(
        group.recipes[group.preferred].requirements.as_slice(),
        [only] if matches!(only.input, crate::supply::Input::Good(index) if index == good)
    )
}

/// Returns the transient boat way on a level record.
#[must_use]
pub fn boat_wear_way(record: &crate::LevelRecord) -> Option<crate::boat_wear::BoatWay> {
    record.boat_wear.way
}

/// Takes and clears the transient boat way on a level record.
pub fn take_boat_wear_way(record: &mut crate::LevelRecord) -> Option<crate::boat_wear::BoatWay> {
    record.boat_wear.way.take()
}

/// Adds one staffed day to a level record's boat wear.
pub fn add_boat_wear_day(
    record: &mut crate::LevelRecord,
    staffed: &ck_sim::exact_ratio::ExactRatio,
) {
    record.add_boat_day(staffed);
}

/// Returns total staffed places on a level record for `method`.
#[must_use]
pub fn level_all_places(record: &crate::LevelRecord, method: &Method) -> Option<u64> {
    record.all_places(method)
}

/// Whether `to_order.finished` is empty.
#[must_use]
pub fn to_order_finished_is_empty(to_order: &crate::to_order::ToOrder) -> bool {
    to_order.finished.is_empty()
}

/// Whether two `ToOrder` records have equal `unfinished` maps.
#[must_use]
pub fn to_order_unfinished_eq(
    left: &crate::to_order::ToOrder,
    right: &crate::to_order::ToOrder,
) -> bool {
    left.unfinished == right.unfinished
}

/// Returns the building level index of an `EveningWork` row.
#[must_use]
pub const fn evening_work_level(row: &EveningWork) -> u32 {
    row.test_level()
}

/// Runs the noon contract stage and returns reconciling flow segments with per-place stage allowances.
///
/// # Errors
/// Returns an error if contract execution fails.
pub fn run_noon_stage_traced_with_stages(
    rules: &Rules,
    state: &mut EconomyState,
    today: Date,
    nearby: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<(Vec<Segment>, Option<Vec<PlaceAssetStage>>), DataError> {
    crate::contracts::run_noon_stage_traced_with_stages(rules, state, today, nearby, now)
}

/// Runs noon consumption into `segments` with optional contract stage allowances.
///
/// # Errors
/// Returns an error if consumption fails.
#[expect(
    clippy::too_many_arguments,
    reason = "Forwards noon consumption parameters directly for hospitality replay tests."
)]
pub fn run_noon_consumption_segments(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<Segment>>,
    stages: Option<Vec<PlaceAssetStage>>,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    crate::daily_consumption::run_noon_consumption(
        rules,
        state,
        date,
        prices,
        degree_hours,
        latitudes,
        shelter,
        segments,
        stages,
    )
}

/// Runs `market::run_group_market` on one isolated place with empty visits and default estate locks.
///
/// # Errors
/// Returns an error if the market step fails.
pub fn run_lone_group_market(
    rules: &Rules,
    place: PlaceState,
    opening: bool,
    noon_date: Option<Date>,
) -> Result<PlaceState, DataError> {
    crate::market::run_lone_group_market(rules, place, opening, noon_date)
}

/// The day's number, as herds count the days since they were fed.
#[must_use]
pub fn day_number(date: Date) -> u32 {
    crate::herd_condition::day_number(date)
}

/// Liquidates a building whose owners cannot pay its wages, in a place where estates hold nothing.
///
/// # Errors
/// Returns an error for stock or employment that does not fit the rules.
pub fn liquidate_insolvent(
    rules: &Rules,
    place: &mut PlaceState,
    debtor: usize,
    quality: &crate::FarmlandQuality,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    crate::liquidation_payday::liquidate_insolvent(rules, place, debtor, quality, ledger)
}

/// Takes what a home gives in a sale or an exchange out of its store and its accounts, and returns its age.
///
/// # Errors
/// Returns an error for a home that holds too little.
pub fn pay_out_of_home(
    rules: &Rules,
    locks: &PlaceEstateLocks,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
) -> Result<crate::spoilage::Ages, DataError> {
    let exchange = crate::swap::Exchange {
        rules,
        estate_locks: Some(locks),
        accounts: true,
        kept: Kept::default(),
    };
    exchange.pay_source(place, 0, pop, good, units)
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

/// What a waiting supper has noted of the goods that left a place.
#[must_use]
pub fn supper_left<'a>(
    supper: &'a crate::SupperState,
    place: &str,
) -> Option<&'a BTreeMap<String, Vec<u64>>> {
    Some(&supper.pending.as_ref()?.places.get(place)?.left)
}

/// Whether the work of a pop's people fits who is at home.
#[must_use]
pub fn has_rosters(rules: &Rules, place: &PlaceState, pop: usize) -> bool {
    crate::place_ageing::rosters(rules, place, pop).is_some()
}

/// What a home keeps of a good in one place.
#[must_use]
pub fn kept_in(kept: &Kept, place: crate::food_plan::GrainPlace, good: usize) -> u64 {
    kept.at(place, good)
}

/// What a home may still give for ready food, by where it lies and by good.
#[must_use]
pub fn kept_for_food(kept: &Kept) -> &[(crate::food_plan::GrainPlace, usize, u64)] {
    kept.for_food()
}

/// The lots of food in a place's buildings by household.
///
/// # Errors
/// Returns an error for stock that does not fit the rules.
pub fn divide_lots(
    rules: &Rules,
    supply: &PlaceState,
    prices: &[u64],
) -> Result<crate::food_lots::FoodLots, DataError> {
    crate::food_lots::FoodLots::divide(rules, supply, prices)
}

/// A household's units of a food in a building.
#[must_use]
pub fn lot_of(lots: &crate::food_lots::FoodLots, building: usize, pop: usize, good: usize) -> u64 {
    lots.of(building, pop, good)
}

/// All the cargo that comes to a home within its view.
#[must_use]
pub fn cargo_ahead(ahead: &crate::food_energy::FoodAhead) -> u128 {
    ahead.test_cargo()
}

/// What a place's pops hold and order as its market opens.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn market_snapshot(
    rules: &Rules,
    place: &PlaceState,
    taste: Option<&TasteSnapshot<'_>>,
    locks: &PlaceEstateLocks,
) -> Result<crate::swap::PlaceMarketSnapshot, DataError> {
    crate::swap::PlaceMarketSnapshot::new(rules, place, taste, locks)
}

/// Whether a trip can carry home what it bought and what was added to it.
#[must_use]
pub fn assigns_home_appending(
    trip: &crate::trade_data::expedition::Expedition,
    rules: &Rules,
    bought: &[u64],
    appended: &[u64],
) -> bool {
    trip.assigns_home_appending(rules, bought, appended)
}

/// Turns a trip round at its destination.
///
/// # Errors
/// Returns an error for a load that the trip cannot move.
pub fn start_back(
    trip: &mut crate::trade_data::expedition::Expedition,
    rules: &Rules,
) -> Result<(), DataError> {
    trip.start_back(rules)
}

/// Each household's part of each good in each building, as the noon market counts it.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn spare_parts(rules: &Rules, place: &PlaceState) -> Result<Vec<Vec<Vec<u128>>>, DataError> {
    crate::swap::BuildingParts::new_with(rules, place, &place.prices_milli, 0)
        .map(|parts| parts.spare)
}
