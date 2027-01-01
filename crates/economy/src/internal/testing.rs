//! What only the tests of the crates above this one need of its private parts. It is in no production build.

pub use crate::budget::building_plan;
pub use crate::budget::orders_with_views;
pub use crate::clothing::draw;
pub use crate::daily_production::holds_debits_and_attendance::sample_attendance;
pub use crate::daily_stage::morning_planning::plan_place_morning;
pub use crate::daily_stage::morning_planning::plan_place_morning_at;
pub use crate::food_draw::butcher_emergency;
pub use crate::food_targets::pop_target_units;
pub use crate::food_targets::projected_buy_units;
pub use crate::food_targets::projected_pop_order_units;
pub use crate::fuel::draw_and_burn;
pub use crate::fuel::fuel_daily_need;
pub use crate::local_employment::assign_job;
pub use crate::local_employment::fill_local_hiring;
pub use crate::market::opening_and_dispatch::run_noon_market_traced;
pub use crate::market_orders::daily_market_orders;
pub use crate::market_prices::update_daily_prices;
pub use crate::method_rules::ordinary_places_per_level;
pub use crate::recruitment::move_open_positions_with_floors;
pub use crate::rent_collection::collect_monthly_rent;
pub use crate::storehouse_payments::charge_storehouse_fees;
pub use crate::storehouse_payments::pay_storehouse_fee;
pub use crate::supply::cached_plan;
pub use crate::swap::run_daily_swaps;
pub use crate::swap::run_noon_exchange;
pub use crate::swap::run_noon_exchange_with_locks;
pub use crate::wage_offers::commit_wage_offers;
pub use crate::wage_payments::pay_committed_wages;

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

/// The units of a good that the noon market's orders fund for the work of one building, where no culture is known.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn funded_building_input(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    building: usize,
    good: usize,
) -> Result<u128, DataError> {
    let wanted = crate::budget::Destination::BuildingInput { building, good };
    let snapshot = crate::swap::PlaceMarketSnapshot::new(rules, place, None, locks)?;
    Ok(snapshot
        .funded_orders()
        .iter()
        .flatten()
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
    crate::daily_consumption::run_consumption_phase(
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
        crate::daily_consumption::ConsumptionPhase::Supper,
    )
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
