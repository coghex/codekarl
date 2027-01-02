//! Daily consumption.

use ck_economy::contracts::PlaceAssetStage;
use ck_economy::internal::day::supper_state::pantry_interval;
use ck_economy::internal::day::{
    add_counter_units, add_daily_good, daily_ownership, missing_data, pop_occupied_stock,
    pop_store_limits, prepare_place_counters, route_pop_surplus_aged, total_state_herds,
    total_state_stored_goods, total_stored_goods, volume_used,
};
use ck_economy::{
    DailyConsumptionLedger, DataError, EconomyState, HousingFill, PlaceState, Rules, contracts,
    daily_ledger, housing_fill, rehydrate_market_prices, spoilage,
};
use ck_economy_consumption::internal::day::evening_meal::{FirstRows, Moves};
use ck_economy_consumption::internal::day::food_energy::last_resort::GrainRights;
use ck_economy_consumption::internal::day::food_energy::plate::Foods;
use ck_economy_consumption::internal::day::food_energy::supper::Table;
use ck_economy_consumption::internal::day::{
    OwnerTurn, clientship, clothing, consume_pop_energy, credit_culture_use, evening_meal,
    finish_pop_energy_meal, fuel,
};
use ck_sim::Date;
use rayon::prelude::{IndexedParallelIterator, IntoParallelRefMutIterator, ParallelIterator};
use std::collections::BTreeMap;

#[cfg(test)]
#[path = "noon_replay_probe.rs"]
pub(crate) mod noon_replay_probe;

#[cfg(test)]
#[path = "daily_consumption_tests.rs"]
mod tests;

/// Run drawing, eating, needs drift and the first-of-month satisfaction drift as one atomic daily step.
///
/// # Errors
/// Returns a named data error for invalid saved dimensions, missing rates or curves, or arithmetic overflow;
/// `state` is unchanged on error.
pub fn run_daily_consumption(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
) -> Result<Vec<Vec<u16>>, DataError> {
    run_daily_consumption_with_ledger(rules, state, date).map(|(intake, _)| intake)
}

#[expect(
    clippy::too_many_lines,
    reason = "Surplus limits, reserved stock and the overflow route are handled together."
)]
pub(crate) fn shed_pop_surplus(
    rules: &Rules,
    place: &mut PlaceState,
    giver: usize,
    ledger: &mut DailyConsumptionLedger,
    locks: &contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    let people = place.pops[giver]
        .workers
        .checked_add(place.pops[giver].dependents)
        .ok_or_else(|| missing_data("pop.size".to_owned(), "population size overflow"))?;
    let mut shed = Vec::new();
    for (good, &stock) in place.pops[giver].stock.iter().enumerate() {
        locks
            .personal_available(giver, good, stock)
            .ok_or_else(|| missing_data("surplus.estate".into(), "invalid personal lock"))?;
    }
    for good in 0..rules.goods.len() {
        let (cap, _) = pop_store_limits(rules, people, good)?;
        let stock = place.pops[giver].stock[good];
        let occupied = pop_occupied_stock(rules, &place.pops[giver])?[good];
        let extra = occupied.saturating_sub(cap).min(stock).min(
            locks
                .personal_available(giver, good, stock)
                .ok_or_else(|| missing_data("surplus.estate".into(), "invalid personal lock"))?,
        );
        if extra > 0 {
            let mut age = spoilage::Ages::default();
            place.pops[giver]
                .consumption
                .stock_spoilage
                .transfer(
                    &mut age,
                    u32::try_from(good)
                        .map_err(|_| missing_data("surplus.age".into(), "invalid good"))?,
                    stock,
                    extra,
                    0,
                    1,
                )
                .ok_or_else(|| missing_data("surplus.age".into(), "invalid spoilage age"))?;
            fuel::debit_comfort_first(rules, &mut place.pops[giver], good, extra);
            place.pops[giver].stock[good] -= extra;
            shed.push((good, extra, age));
        }
    }
    let (_, capacity) = pop_store_limits(rules, people, 0)?;
    let home = ck_economy::internal::day::HomeSize::of(rules, &place.pops[giver])?;
    while home.used_ml(rules, &pop_occupied_stock(rules, &place.pops[giver])?)?
        > capacity.max(home.open_ml)
    {
        let good = (0..rules.goods.len())
            .filter(|&i| {
                place.pops[giver].stock[i] > 0
                    && locks
                        .personal_available(giver, i, place.pops[giver].stock[i])
                        .is_some_and(|available| available > 0)
                    && !rules.goods[i].stacked_outside
                    && rules.goods[i].volume_ml > 0
            })
            .min_by(|&a, &b| {
                (u128::from(place.prices_milli[a]) * u128::from(rules.goods[b].volume_ml))
                    .cmp(
                        &(u128::from(place.prices_milli[b]) * u128::from(rules.goods[a].volume_ml)),
                    )
                    .then(a.cmp(&b))
            });
        let Some(good) = good else {
            let held = place.pops[giver]
                .stock
                .iter()
                .enumerate()
                .any(|(index, &stock)| {
                    locks
                        .personal_available(giver, index, stock)
                        .is_some_and(|available| available < stock)
                });
            if held {
                break;
            }
            return Err(missing_data(
                "surplus.volume".to_owned(),
                "over capacity without a stored good",
            ));
        };
        let over =
            volume_used(rules, &pop_occupied_stock(rules, &place.pops[giver])?, None)? - capacity;
        let volume = u128::from(rules.goods[good].volume_ml);
        let units = u64::try_from(
            over.div_ceil(volume).min(u128::from(
                locks
                    .personal_available(giver, good, place.pops[giver].stock[good])
                    .ok_or_else(|| {
                        missing_data("surplus.estate".into(), "invalid personal lock")
                    })?,
            )),
        )
        .expect("bounded by stock");
        let mut age = spoilage::Ages::default();
        let stock = place.pops[giver].stock[good];
        place.pops[giver]
            .consumption
            .stock_spoilage
            .transfer(
                &mut age,
                u32::try_from(good)
                    .map_err(|_| missing_data("surplus.age".into(), "invalid good"))?,
                stock,
                units,
                0,
                1,
            )
            .ok_or_else(|| missing_data("surplus.age".into(), "invalid spoilage age"))?;
        fuel::debit_comfort_first(rules, &mut place.pops[giver], good, units);
        place.pops[giver].stock[good] -= units;
        shed.push((good, units, age));
    }
    for (good, amount, mut age) in shed {
        let lost = route_pop_surplus_aged(
            rules,
            &ck_economy_consumption::internal::day::food_plan::alms::alms_day_of(rules, place)?,
            &ck_economy_production::internal::day::LiveCaps,
            &mut place.pops,
            &mut place.buildings,
            giver,
            good,
            amount,
            &mut age,
        )?;
        if lost == 0 {
            continue;
        }
        add_daily_good(&mut ledger.lost, good, lost, "ledger.daily.lost")?;
        add_counter_units(
            &mut place.counters.current.lost,
            rules.goods.len(),
            good,
            lost,
            "counters.lost",
        )?;
        place.counters.current.losses = place
            .counters
            .current
            .losses
            .checked_add(lost)
            .ok_or_else(|| missing_data("counters.losses".to_owned(), "place loss overflow"))?;
        place.pops[giver].counters.current.losses = place.pops[giver]
            .counters
            .current
            .losses
            .checked_add(lost)
            .ok_or_else(|| missing_data("counters.losses".to_owned(), "pop loss overflow"))?;
    }
    Ok(())
}

pub(crate) fn run_daily_consumption_with_ledger(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    if state
        .places
        .iter()
        .any(|place| place.prices_milli.len() != rules.goods.len())
    {
        let mut next = state.clone();
        rehydrate_market_prices(rules, &mut next)?;
        let result = run_daily_consumption_with_ledger(rules, &mut next, date)?;
        *state = next;
        return Ok(result);
    }
    let prices: Vec<Vec<u64>> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    run_daily_consumption_at_prices(
        rules,
        state,
        date,
        &prices,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        None,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The daily consumption wrapper forwards map inputs and ledger segments."
)]
pub(crate) fn run_daily_consumption_at_prices(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<daily_ledger::Segment>>,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    run_daily_consumption_at_prices_with_stages(
        rules,
        state,
        date,
        prices,
        degree_hours,
        latitudes,
        shelter,
        segments,
        None,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The daily driver forwards its captured price and asset stages."
)]
pub(crate) fn run_daily_consumption_at_prices_with_stages(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<daily_ledger::Segment>>,
    contract_stages: Option<Vec<PlaceAssetStage>>,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    run_daily_consumption_impl(
        rules,
        state,
        date,
        prices,
        degree_hours,
        latitudes,
        shelter,
        segments,
        contract_stages,
        true,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ConsumptionPhase {
    ExplicitMeal,
    Noon,
    Supper,
}

#[expect(
    clippy::too_many_arguments,
    reason = "Noon retains the price and allowance input for supper."
)]
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) fn run_noon_consumption(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<daily_ledger::Segment>>,
    contract_stages: Option<Vec<PlaceAssetStage>>,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    check_noon_boundary(state, date)?;
    run_consumption_phase(
        rules,
        state,
        date,
        prices,
        degree_hours,
        latitudes,
        shelter,
        segments,
        contract_stages,
        true,
        ConsumptionPhase::Noon,
    )
}

fn check_noon_boundary(state: &EconomyState, date: Date) -> Result<(), DataError> {
    if date.hour != 12 {
        return Err(missing_data("supper.boundary".into(), "invalid noon clock"));
    }
    if state.supper.pending.is_some() {
        return Err(missing_data(
            "supper.boundary".into(),
            "previous supper not completed",
        ));
    }
    Ok(())
}

/// The daily driver owns the whole transaction, including the unmodified caller state.
///
/// # Errors
/// Returns the data error, or asks for a replay in serial order.
#[expect(
    clippy::too_many_arguments,
    reason = "Noon retains the captured daily inputs."
)]
pub(crate) fn run_noon_consumption_in_transaction(
    rules: &Rules,
    next: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: &mut Vec<daily_ledger::Segment>,
    contract_stages: Option<Vec<PlaceAssetStage>>,
    parallel: bool,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), ConsumptionError> {
    check_noon_boundary(next, date)?;
    rules.validate("economy rules")?;
    consume_in_transaction(
        rules,
        next,
        date,
        prices,
        degree_hours,
        latitudes,
        shelter,
        Some(segments),
        contract_stages,
        parallel,
        ConsumptionPhase::Noon,
        None,
    )
}

/// Why a noon of consumption did not stand.
#[derive(Debug)]
pub(crate) enum ConsumptionError {
    /// The data are wrong.
    Data(DataError),
    /// Speculative place work failed; the private daily world must be discarded.
    Retry,
}

impl From<DataError> for ConsumptionError {
    fn from(error: DataError) -> Self {
        Self::Data(error)
    }
}

impl ConsumptionError {
    /// The data error. A request for a replay has been met before this is asked.
    #[must_use]
    pub(crate) fn data(self) -> DataError {
        match self {
            Self::Data(error) => error,
            Self::Retry => {
                unreachable!("serial or locally restored consumption cannot request replay")
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "The daily consumption transaction shares map inputs, hospitality passes, counters and ledger segments."
)]
pub(crate) fn run_daily_consumption_impl(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<daily_ledger::Segment>>,
    contract_stages: Option<Vec<PlaceAssetStage>>,
    parallel: bool,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    run_consumption_phase(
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
        ConsumptionPhase::ExplicitMeal,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The staged consumption helper mirrors run_consumption_phase with caller-owned rollback places."
)]
pub(super) fn run_consumption_phase_staged(
    rules: &Rules,
    state: &mut EconomyState,
    original_places: &[PlaceState],
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<daily_ledger::Segment>>,
    contract_stages: Option<Vec<PlaceAssetStage>>,
    parallel: bool,
    phase: ConsumptionPhase,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    rules.validate("economy rules")?;
    consume_in_transaction(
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
        phase,
        Some(original_places),
    )
    .map_err(ConsumptionError::data)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Standalone meals own their transaction."
)]
pub(super) fn run_consumption_phase(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<daily_ledger::Segment>>,
    contract_stages: Option<Vec<PlaceAssetStage>>,
    parallel: bool,
    phase: ConsumptionPhase,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    rules.validate("economy rules")?;
    let mut next = state.clone();
    let result = consume_in_transaction(
        rules,
        &mut next,
        date,
        prices,
        degree_hours,
        latitudes,
        shelter,
        segments,
        contract_stages,
        parallel,
        phase,
        Some(&state.places),
    )
    .map_err(ConsumptionError::data)?;
    *state = next;
    Ok(result)
}

/// Runs the supper phase of [`run_consumption_phase`] for integration tests.
///
/// # Errors
/// Returns an error if validation or supper consumption fails.
#[cfg(any(test, feature = "test-fixtures"))]
#[expect(
    clippy::too_many_arguments,
    reason = "Forwards supper consumption parameters directly to run_consumption_phase."
)]
pub(crate) fn run_supper_phase(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<daily_ledger::Segment>>,
    contract_stages: Option<Vec<PlaceAssetStage>>,
    parallel: bool,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    run_consumption_phase(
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
        ConsumptionPhase::Supper,
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The ordered consumption transaction shares the place and hospitality passes."
)]
fn consume_in_transaction(
    rules: &Rules,
    next: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    mut segments: Option<&mut Vec<daily_ledger::Segment>>,
    contract_stages: Option<Vec<PlaceAssetStage>>,
    parallel: bool,
    phase: ConsumptionPhase,
    original: Option<&[PlaceState]>,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), ConsumptionError> {
    if phase == ConsumptionPhase::Noon && next.supper.opened_at.is_none() {
        let noon = ck_sim::GameTime::from_date(date)
            .map_err(|_| missing_data("supper.boundary".into(), "invalid noon date"))?
            .hours();
        next.supper.opened_at = Some(noon);
    }
    let mut ledger = DailyConsumptionLedger {
        stock_before: total_state_stored_goods(rules, next)?,
        herds_before: total_state_herds(next, rules.herd_species.len())?,
        ..DailyConsumptionLedger::place_totals(rules)
    };

    let hospitality_lords: BTreeMap<(usize, usize), Vec<u64>> =
        if phase != ConsumptionPhase::Noon && clientship::is_hospitality_day(date) {
            let mut map = BTreeMap::new();
            for (place_index, place) in next.places.iter().enumerate() {
                for (pop_index, pop) in place.pops.iter().enumerate() {
                    let clients = clientship::hospitality_clients(rules, &next.contracts, pop.id);
                    if !clients.is_empty() {
                        map.insert((place_index, pop_index), clients);
                    }
                }
            }
            map
        } else {
            BTreeMap::new()
        };

    let place_count = next.places.len();
    if contract_stages
        .as_ref()
        .is_some_and(|stages| stages.len() != place_count)
    {
        return Err(missing_data(
            "supper.contracts".into(),
            "contract asset stage dimensions do not match places",
        )
        .into());
    }
    let good_count = rules.goods.len();
    let mut stock_openings = Vec::with_capacity(place_count);
    let mut locks_by_place = Vec::with_capacity(place_count);
    let mut owners_by_place = Vec::with_capacity(place_count);
    let mut allowances_by_place = Vec::with_capacity(place_count);
    let mut grain_by_place = Vec::with_capacity(place_count);
    let mut housing_by_place = Vec::with_capacity(place_count);
    let mut opened_by_place = Vec::with_capacity(place_count);
    let mut ticked_by_place = Vec::with_capacity(place_count);
    let mut butchered_by_place = Vec::with_capacity(place_count);
    let mut parts_by_place = Vec::with_capacity(place_count);
    let mut lost_by_place = Vec::with_capacity(place_count);
    let mut fuel_deltas = Vec::with_capacity(place_count);
    let mut intake_by_place = Vec::with_capacity(place_count);
    let mut first_rows = Vec::with_capacity(place_count);

    // Pass 1: every client eats before winter hospitality.
    let foods = (phase == ConsumptionPhase::Supper)
        .then(|| {
            Foods::new(&rules.goods).ok_or_else(|| missing_data("goods".into(), "invalid foods"))
        })
        .transpose()?;
    let inputs = PlaceConsumptionInputs {
        rules,
        date,
        prices,
        degree_hours,
        latitudes,
        shelter,
        contracts: &next.contracts,
        culture_goods: &next.culture_goods,
        hospitality_lords: &hospitality_lords,
        segments: segments.is_some(),
        phase,
        pending: next.supper.pending.as_ref(),
        first_noon: next.supper.last_completed.is_none(),
        foods: foods.as_ref(),
    };
    let results = if let Some(original) = original {
        inputs.run(&mut next.places, original, &mut ledger, parallel)?
    } else {
        inputs.run_private(&mut next.places, &mut ledger, parallel)?
    };
    for result in results {
        stock_openings.push(result.stock_opening);
        locks_by_place.push(result.locks);
        owners_by_place.push(result.owners);
        allowances_by_place.push(result.allowances);
        grain_by_place.push(result.grain);
        housing_by_place.push(result.housing);
        opened_by_place.push(result.moved.opened);
        ticked_by_place.push(result.moved.ticked);
        butchered_by_place.push(result.moved.butchered);
        parts_by_place.push(result.moved.taken_apart);
        lost_by_place.push(result.moved.lost);
        fuel_deltas.push(result.fuel);
        intake_by_place.push(result.intake);
        first_rows.push(result.first_rows);
    }
    for rows in [
        &mut opened_by_place,
        &mut ticked_by_place,
        &mut butchered_by_place,
        &mut parts_by_place,
        &mut lost_by_place,
    ] {
        rows.resize_with(place_count, || vec![0; good_count]);
    }

    if phase == ConsumptionPhase::Noon {
        let noon = ck_sim::GameTime::from_date(date)
            .map_err(|_| missing_data("supper.boundary".into(), "invalid noon date"))?
            .hours();
        let mut places = BTreeMap::new();
        for (index, place) in next.places.iter().enumerate() {
            let allowances = place
                .pops
                .iter()
                .zip(&allowances_by_place[index])
                .filter(|(_, row)| row.iter().any(|&amount| amount > 0))
                .map(|(pop, row)| (pop.id, row.clone()))
                .collect();
            let remaining_contracts = if let Some(stages) = &contract_stages {
                Some(
                    stages
                        .get(index)
                        .and_then(|stage| stage.remaining_for_supper(place))
                        .ok_or_else(|| {
                            missing_data(
                                "supper.contracts".into(),
                                "invalid remaining contract share",
                            )
                        })?,
                )
            } else {
                None
            };
            places.insert(
                place.id.clone(),
                ck_economy::internal::day::supper_state::SupperPlace {
                    prices: prices[index].clone(),
                    allowances,
                    stage: remaining_contracts,
                    noon_close: Vec::new(),
                    noon_pantry: Vec::new(),
                    pantry_returned: vec![0; good_count],
                    pantry_left: vec![0; good_count],
                    entered: BTreeMap::new(),
                    left: BTreeMap::new(),
                    keeping: Vec::new(),
                },
            );
        }
        next.supper.pending =
            Some(ck_economy::internal::day::supper_state::PendingSupper { noon, places });
    }

    // Pass 2: winter hospitality (1–10 December, CK-475 §4.2), fed by base clients after their own meals.
    if !hospitality_lords.is_empty() {
        let mut hospitality_stages = if let Some(stages) = contract_stages {
            if stages.len() != place_count {
                return Err(missing_data(
                    "food.hospitality".into(),
                    "contract asset stage dimensions do not match places",
                )
                .into());
            }
            stages
        } else {
            let mut fresh = Vec::with_capacity(place_count);
            for place in &next.places {
                let assets = PlaceAssetStage::snapshot_for_book(place, &next.contracts)
                    .ok_or_else(|| {
                        missing_data(
                            "food.hospitality".into(),
                            "invalid hospitality asset ownership snapshot",
                        )
                    })?;
                fresh.push(assets);
            }
            fresh
        };
        for ((lord_place_index, lord_pop_index), clients) in hospitality_lords {
            let latitude = *latitudes
                .get(&next.places[lord_place_index].id)
                .unwrap_or(&0);
            let meal = clientship::feed_hospitality_lord(
                rules,
                next,
                lord_place_index,
                lord_pop_index,
                &clients,
                &owners_by_place,
                &mut allowances_by_place,
                &mut grain_by_place,
                &mut hospitality_stages,
                &locks_by_place,
                prices,
                latitude,
                date.month,
                &mut ledger,
                &mut opened_by_place,
            )
            .ok_or_else(|| {
                missing_data(
                    "food.hospitality".into(),
                    "invalid winter hospitality cohort, supply or credit",
                )
            })?;
            let (fuel_need, fuel_burned) = fuel_deltas[lord_place_index][lord_pop_index];
            // The feeder above records food at the supplying place. Only the
            // lord's own finishing movements belong to this place's rows.
            let opened_before = ledger.opened.clone();
            let ticked_before = ledger.ticked.clone();
            let butchered_before = ledger.butchered.clone();
            let parts_before = ledger.taken_apart.clone();
            let lost_before = ledger.lost.clone();
            let intake_pm = if phase == ConsumptionPhase::Supper {
                ck_economy_consumption::internal::day::food_energy::record_childhood_meal(
                    rules,
                    &mut next.places[lord_place_index].pops[lord_pop_index],
                    &meal.cells,
                )
                .ok_or_else(|| {
                    missing_data("food.hospitality".into(), "invalid hosted childhood intake")
                })?;

                ck_economy_consumption::internal::day::meal_energy::credit_meal(
                    rules,
                    &next.places[lord_place_index],
                    lord_pop_index,
                    &meal,
                    &mut ledger,
                )?;
                next.places[lord_place_index].pops[lord_pop_index]
                    .consumption
                    .food_part_pm
            } else {
                finish_pop_energy_meal(
                    rules,
                    &mut next.places[lord_place_index],
                    lord_pop_index,
                    &housing_by_place[lord_place_index].pops[lord_pop_index],
                    fuel_need,
                    fuel_burned,
                    &meal,
                    &prices[lord_place_index],
                    &mut ledger,
                )?
            };
            for (row, before, after) in [
                (
                    &mut opened_by_place[lord_place_index],
                    &opened_before,
                    &ledger.opened,
                ),
                (
                    &mut ticked_by_place[lord_place_index],
                    &ticked_before,
                    &ledger.ticked,
                ),
                (
                    &mut butchered_by_place[lord_place_index],
                    &butchered_before,
                    &ledger.butchered,
                ),
                (
                    &mut parts_by_place[lord_place_index],
                    &parts_before,
                    &ledger.taken_apart,
                ),
                (
                    &mut lost_by_place[lord_place_index],
                    &lost_before,
                    &ledger.lost,
                ),
            ] {
                for ((total, &before), &after) in row.iter_mut().zip(before).zip(after) {
                    *total = total.checked_add(after - before).ok_or_else(|| {
                        missing_data("ledger.consumption".into(), "daily movement overflow")
                    })?;
                }
            }
            intake_by_place[lord_place_index][lord_pop_index] = intake_pm;
        }
    }

    // Pass 3: surplus shedding, counters and per-place ledger reconciliation.
    for place_index in 0..place_count {
        let place = &mut next.places[place_index];
        let locks = &locks_by_place[place_index];
        let lost_before = ledger.lost.clone();
        for giver in 0..place.pops.len() {
            shed_pop_surplus(rules, place, giver, &mut ledger, locks)?;
        }
        // All meals of the day are final now, the lords' at their clients' among them.
        let mut made = vec![0; good_count];
        if phase != ConsumptionPhase::Noon
            && let Some((good, loads)) =
                ck_economy_consumption::internal::day::dated_alms::settle_day(rules, place)?
        {
            made[good] = loads.made;
            add_daily_good(&mut ledger.made, good, loads.made, "ledger.daily.made")?;
            add_daily_good(&mut ledger.lost, good, loads.lost, "ledger.daily.lost")?;
        }
        for good_index in 0..good_count {
            let extra_lost = ledger.lost[good_index] - lost_before[good_index];
            lost_by_place[place_index][good_index] = lost_by_place[place_index][good_index]
                .checked_add(extra_lost)
                .ok_or_else(|| missing_data("ledger.consumption".into(), "daily loss overflow"))?;
            let opened = opened_by_place[place_index][good_index];
            let ticked = ticked_by_place[place_index][good_index];
            let butchered = butchered_by_place[place_index][good_index];
            add_counter_units(
                &mut place.counters.current.used_by_pops,
                good_count,
                good_index,
                opened.checked_add(ticked).ok_or_else(|| {
                    missing_data("counters.used_by_pops".to_owned(), "daily use overflow")
                })?,
                "counters.used_by_pops",
            )?;
            add_counter_units(
                &mut place.counters.current.produced,
                good_count,
                good_index,
                butchered,
                "counters.produced",
            )?;
        }
        if let (Some(opening), Some(rows)) =
            (stock_openings[place_index].clone(), segments.as_deref_mut())
        {
            let fail =
                || missing_data("ledger.consumption".into(), "invalid daily movement totals");
            let closing = total_stored_goods(rules, place)?;
            let moved = Moves {
                opened: opened_by_place[place_index].clone(),
                ticked: ticked_by_place[place_index].clone(),
                butchered: butchered_by_place[place_index].clone(),
                made,
                taken_apart: parts_by_place[place_index].clone(),
                lost: lost_by_place[place_index].clone(),
            };
            if let Some(first) = first_rows[place_index].take() {
                let pending = next.supper.pending.as_ref();
                let evening = pending
                    .and_then(|pending| pending.places.get(&place.id))
                    .and_then(|saved| first.rows(saved, opening, &moved, closing))
                    .ok_or_else(fail)?;
                rows.extend(evening);
            } else {
                let phase = daily_ledger::Phase::Consumption;
                rows.push(moved.segment(phase, opening, closing).ok_or_else(fail)?);
            }
        }
    }
    if phase == ConsumptionPhase::Supper
        && segments
            .as_ref()
            .is_none_or(|rows| rows.len() != place_count * 4)
    {
        return Err(missing_data(
            "ledger.supper".into(),
            "missing or duplicate supper segment",
        )
        .into());
    }
    ck_economy::internal::day::trade_data::number_held(&mut next.places, &mut next.trade)?;
    credit_culture_use(next, &ledger.culture_used, date.year)?;
    ledger.stock_after = total_state_stored_goods(rules, next)?;
    ledger.herds_after = total_state_herds(next, rules.herd_species.len())?;
    if phase == ConsumptionPhase::Supper {
        next.supper.last_completed = Some(
            ck_sim::GameTime::from_date(date)
                .map_err(|_| missing_data("supper.boundary".into(), "invalid date"))?
                .hours(),
        );
        next.supper.pending = None;
        next.tell_supper();
        // A last resort may have eaten grain that was promised to a mill. So the deliveries are accepted again with what is left.
        for place in &mut next.places {
            ck_economy_consumption::food_plan::renew(rules, place, &next.contracts)?;
        }
    }
    Ok((intake_by_place, ledger))
}

struct PlaceConsumptionInputs<'a> {
    rules: &'a Rules,
    date: Date,
    prices: &'a [Vec<u64>],
    degree_hours: &'a BTreeMap<String, u64>,
    latitudes: &'a BTreeMap<String, i32>,
    shelter: &'a BTreeMap<String, u64>,
    contracts: &'a contracts::ContractBook,
    culture_goods: &'a BTreeMap<String, Vec<ck_economy::internal::day::culture_goods::CultureGood>>,
    hospitality_lords: &'a BTreeMap<(usize, usize), Vec<u64>>,
    segments: bool,
    phase: ConsumptionPhase,
    pending: Option<&'a ck_economy::internal::day::supper_state::PendingSupper>,
    first_noon: bool,
    /// What the rules say of every food, at supper.
    foods: Option<&'a Foods>,
}

struct PlaceConsumption {
    stock_opening: Option<Vec<u64>>,
    locks: contracts::PlaceEstateLocks,
    owners: Vec<Vec<u64>>,
    allowances: Vec<Vec<u64>>,
    /// What the homes may still take of the unmilled grain in the buildings, for a last resort (CK-895).
    grain: GrainRights,
    housing: HousingFill,
    moved: Moves,
    fuel: Vec<(u64, u64)>,
    intake: Vec<u16>,
    first_rows: Option<FirstRows>,
}

impl PlaceConsumptionInputs<'_> {
    fn run(
        &self,
        places: &mut [PlaceState],
        original: &[PlaceState],
        ledger: &mut DailyConsumptionLedger,
        parallel: bool,
    ) -> Result<Vec<PlaceConsumption>, DataError> {
        match self.run_private(places, ledger, parallel) {
            Err(ConsumptionError::Retry) => {
                // An earlier addition to the running ledger may fail before a
                // local error. Restore the original places and replay serially.
                places.clone_from_slice(original);
                self.serial(places, ledger)
            }
            result => result.map_err(ConsumptionError::data),
        }
    }

    fn run_private(
        &self,
        places: &mut [PlaceState],
        ledger: &mut DailyConsumptionLedger,
        parallel: bool,
    ) -> Result<Vec<PlaceConsumption>, ConsumptionError> {
        if parallel && self.speculation_safe(places) {
            self.gather(places, ledger).ok_or(ConsumptionError::Retry)
        } else {
            Ok(self.serial(places, ledger)?)
        }
    }

    fn speculation_safe(&self, places: &[PlaceState]) -> bool {
        let goods = self.rules.goods.len();
        // Legacy paths may index these dimensions without a prior check.
        // Preserve their serial ordering if a malformed place occurs later.
        self.prices.len() == places.len()
            && places.iter().all(|place| {
                place
                    .pops
                    .iter()
                    .all(|pop| pop.consumption.ticking_carries.len() >= goods)
                    && place.buildings.iter().all(|building| {
                        building
                            .storehouse_accounts
                            .as_ref()
                            .is_none_or(|accounts| accounts.communal.len() >= goods)
                    })
            })
    }

    fn gather(
        &self,
        places: &mut [PlaceState],
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<Vec<PlaceConsumption>> {
        let jobs: Vec<_> = places
            .par_iter_mut()
            .enumerate()
            .map(|(index, place)| {
                let mut local = DailyConsumptionLedger::place_totals(self.rules);
                let result = self.consume_place(index, place, &self.prices[index], &mut local);
                result.map(|result| (result, local))
            })
            .collect();

        // Keep the running ledger untouched until the whole gather succeeds.
        let mut merged = ledger.clone();
        let mut results = Vec::with_capacity(places.len());
        for job in jobs {
            let (result, local) = job.ok()?;
            merged.merge_place(local)?;
            results.push(result);
        }
        *ledger = merged;
        Some(results)
    }

    fn serial(
        &self,
        places: &mut [PlaceState],
        ledger: &mut DailyConsumptionLedger,
    ) -> Result<Vec<PlaceConsumption>, DataError> {
        self.prices
            .iter()
            .enumerate()
            .map(|(index, prices)| self.consume_place(index, &mut places[index], prices, ledger))
            .collect()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The ordered place phase shares housing, ownership and the single household pass."
    )]
    fn consume_place(
        &self,
        place_index: usize,
        place: &mut PlaceState,
        day_prices: &[u64],
        ledger: &mut DailyConsumptionLedger,
    ) -> Result<PlaceConsumption, DataError> {
        let rules = self.rules;
        // A meal looks ahead from its own date, also where no earlier step of the day has set the clock.
        ck_economy::internal::day::economy_state::set_clock(place, self.date);
        if self.phase == ConsumptionPhase::Supper {
            let when = ck_sim::GameTime::from_date(self.date)
                .map_err(|_| missing_data("supper.boundary".into(), "invalid date"))?
                .hours();
            for (number, meal) in
                ck_economy::internal::day::food_expedition::feed(rules, place, when)?
            {
                if ledger
                    .expedition_meals
                    .insert((place.id.clone(), number), meal)
                    .is_some()
                {
                    return Err(missing_data(
                        "supper.pack".into(),
                        "duplicate expedition meal",
                    ));
                }
            }
        }
        let good_count = rules.goods.len();
        let stock_opening = self
            .segments
            .then(|| total_stored_goods(rules, place))
            .transpose()?;
        let mut locks = contracts::PlaceEstateLocks::snapshot(place, self.contracts)
            .ok_or_else(|| missing_data("consumption.estate".into(), "invalid estate locks"))?;
        ck_economy_consumption::food_plan::tell(rules, place, &locks);
        let place_degree_hours = *self.degree_hours.get(&place.id).unwrap_or(&0);
        prepare_place_counters(&mut place.counters, good_count)?;
        let (owners, mut allowances) = daily_ownership(place, good_count)?;
        if self.phase == ConsumptionPhase::Supper {
            let saved = self
                .pending
                .and_then(|pending| pending.places.get(&place.id))
                .ok_or_else(|| {
                    missing_data("supper.allowance".into(), "missing noon place rights")
                })?;
            for (pop, row) in place.pops.iter().zip(&mut allowances) {
                if let Some(remaining) = saved.allowances.get(&pop.id) {
                    if remaining.len() != good_count {
                        return Err(missing_data(
                            "supper.allowance".into(),
                            "invalid remaining allowance row",
                        ));
                    }
                    for (cap, &left) in row.iter_mut().zip(remaining) {
                        *cap = (*cap).min(left);
                    }
                } else {
                    row.fill(0);
                }
            }
        }
        let housing = housing_fill(rules, place, *self.shelter.get(&place.id).unwrap_or(&0))?;
        let latitude = *self.latitudes.get(&place.id).unwrap_or(&0);
        let before = Moves::so_far(ledger);
        let mut place_intake = vec![0_u16; place.pops.len()];
        let mut place_fuel = Vec::with_capacity(place.pops.len());
        let present = place
            .market
            .day_presence(good_count)
            .ok_or_else(|| missing_data("consumption.presence".into(), "invalid saved snapshot"))?;
        let taste =
            (!self.culture_goods.is_empty()).then_some(ck_economy::internal::day::TasteSnapshot {
                cultures: self.culture_goods,
                present: &present,
                latitude_e4: None,
            });
        // A lord whose clients feed him has no supper of his own, and his co-owners leave his share for him.
        let no_supper = (0..place.pops.len())
            .map(|pop| self.hospitality_lords.contains_key(&(place_index, pop)))
            .collect::<Vec<_>>();
        if self.phase == ConsumptionPhase::Supper {
            let missing = || missing_data("food.supper".into(), "missing noon place or foods");
            let table = Table {
                rules,
                foods: self.foods.ok_or_else(missing)?,
                prices: day_prices,
                owners: &owners,
                no_supper: &no_supper,
                latitude,
                date: self.date,
            };
            let saved = self
                .pending
                .and_then(|pending| pending.places.get(&place.id))
                .ok_or_else(missing)?;
            let mut served = evening_meal::serve(
                rules,
                place,
                self.contracts,
                self.date,
                &table,
                &saved.keeping,
                (locks, allowances),
                |culture| self.culture_goods.get(culture).map(Vec::as_slice),
                ledger,
            )?;
            #[cfg(any(test, feature = "test-fixtures"))]
            record_last_meal_cache_builds(&served.evening.cache);
            let grain = std::mem::take(&mut served.evening.cache.grain);
            let moved = Moves::so_far(ledger).since(&before);
            return Ok(PlaceConsumption {
                stock_opening,
                locks: served.evening.locks,
                owners,
                allowances: served.evening.allowances,
                grain,
                housing,
                moved: moved.ok_or_else(missing)?,
                fuel: vec![(0, 0); place.pops.len()],
                intake: served.intake,
                first_rows: Some(served.rows),
            });
        }
        let mut meal_cache =
            ck_economy_consumption::internal::day::food_energy::MealPlaceCache::default();
        let mut index = 0;
        while index < place.pops.len() {
            let supply_before = (self.phase == ConsumptionPhase::ExplicitMeal
                && meal_cache.is_populated())
            .then(|| building_supply_totals(place, index));
            let mut turn = OwnerTurn::of(index, &[]);
            let old_need = place.pops[index].consumption.fuel_need_month;
            let old_burned = place.pops[index].consumption.fuel_burned_month;
            fuel::draw_and_burn_with_locks(
                rules,
                place,
                index,
                day_prices,
                ledger,
                &owners,
                &mut allowances,
                place_degree_hours,
                &mut locks,
                &mut turn,
            )?;
            ck_economy_consumption::internal::day::comfort_groups::draw_with_locks(
                rules,
                place,
                index,
                taste.as_ref(),
                day_prices,
                &owners,
                &mut allowances,
                &locks,
                &mut turn,
            )?;
            clothing::draw_with_locks(
                rules,
                place,
                index,
                day_prices,
                &owners,
                &mut allowances,
                &locks,
                &mut turn,
            )?;
            clothing::consume_with_locks(
                rules,
                &mut place.pops[index],
                index,
                day_prices,
                ledger,
                &locks,
            )?;
            let fuel_need = place.pops[index].consumption.fuel_need_month - old_need;
            let fuel_burned = place.pops[index].consumption.fuel_burned_month - old_burned;
            if supply_before.is_some_and(|before| before != building_supply_totals(place, index)) {
                meal_cache.invalidate();
            }
            place_fuel.push((fuel_need, fuel_burned));
            if self.phase == ConsumptionPhase::Noon {
                if self.first_noon {
                    let consumption = &mut place.pops[index].consumption;
                    consumption.food_part_pm = 1000;
                    consumption.last_food_burn = 0;
                    consumption.last_food_eaten = 0;
                    consumption.sustainability = None;
                    consumption.protein_pm = consumption
                        .protein_pm
                        .max(rules.body.protein_pm.saturating_add(1))
                        .max(rules.body.stones_protein_pm);
                    consumption.meal_meat_alcohol_millionths = 0;
                    consumption.meal_salt_milli_g = 0;
                }
                ck_economy_consumption::internal::day::food_energy::apply_noon_meal_health(
                    rules, place, index,
                )
                .ok_or_else(|| missing_data("food.noon".into(), "invalid meal health inputs"))?;
                place_intake[index] =
                    ck_economy_consumption::internal::day::meal_energy::finish_noon_energy(
                        rules,
                        place,
                        index,
                        &housing.pops[index],
                        fuel_need,
                        fuel_burned,
                        day_prices,
                        ledger,
                    )?;
            } else if !self.hospitality_lords.contains_key(&(place_index, index)) {
                let mut turn = OwnerTurn::of(index, &no_supper);
                let culture = self
                    .culture_goods
                    .get(&place.pops[index].culture)
                    .map(Vec::as_slice);
                place_intake[index] = consume_pop_energy(
                    rules,
                    place,
                    index,
                    &owners,
                    &mut allowances,
                    &housing.pops[index],
                    fuel_need,
                    fuel_burned,
                    latitude,
                    self.date.month,
                    ledger,
                    day_prices,
                    culture,
                    &locks,
                    &mut turn,
                    &mut meal_cache,
                )?;
            }
            index += 1;
        }
        ck_economy_production::internal::day::church_light::burn(
            rules,
            place,
            self.date,
            day_prices,
            &locks,
            &mut ledger.opened,
        )?;
        #[cfg(any(test, feature = "test-fixtures"))]
        record_last_meal_cache_builds(&meal_cache);
        let moved = Moves::so_far(ledger)
            .since(&before)
            .ok_or_else(|| missing_data("ledger.consumption".into(), "a day's movement fell"))?;
        Ok(PlaceConsumption {
            stock_opening,
            locks,
            owners,
            allowances,
            grain: meal_cache.grain,
            housing,
            moved,
            fuel: place_fuel,
            intake: place_intake,
            first_rows: None,
        })
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
std::thread_local! {
    static LAST_MEAL_CACHE_BUILDS: std::cell::Cell<(usize, usize)> =
        const { std::cell::Cell::new((0, 0)) };
}

#[cfg(any(test, feature = "test-fixtures"))]
fn record_last_meal_cache_builds(
    cache: &ck_economy_consumption::internal::day::food_energy::MealPlaceCache,
) {
    LAST_MEAL_CACHE_BUILDS.with(|cell| {
        cell.set(ck_economy_consumption::internal::day_tests::meal_cache_builds(cache));
    });
}

#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) fn last_meal_cache_builds() -> (usize, usize) {
    LAST_MEAL_CACHE_BUILDS.with(std::cell::Cell::get)
}

/// Monotone building/storehouse/reserve totals used to detect whether intervening
/// fuel, comfort, or clothing draws in the explicit phase mutated any building input.
fn building_supply_totals(place: &PlaceState, pop: usize) -> (u128, u128, u128, u128, u128, u128) {
    let mut stock = 0_u128;
    let mut communal = 0_u128;
    let mut account = 0_u128;
    let mut make = 0_u128;
    let mut reserve_units = 0_u128;
    let mut reserve_pantry = 0_u128;
    for b in &place.buildings {
        stock += b.stock.iter().map(|&u| u128::from(u)).sum::<u128>();
        if let Some(acc) = &b.storehouse_accounts {
            communal += acc.communal.iter().map(|&u| u128::from(u)).sum::<u128>();
            if let Some(row) = acc.pops.get(pop) {
                account += row.iter().map(|&u| u128::from(u)).sum::<u128>();
            }
        }
        make += b
            .monthly_make
            .values()
            .map(|&u| u128::from(u))
            .sum::<u128>();
        for goods in b.condition.repair_reserve.values() {
            for lot in goods.values() {
                reserve_units += u128::from(lot.earmarked_units);
                reserve_pantry += u128::from(lot.pantry_milli);
            }
        }
    }
    (
        stock,
        communal,
        account,
        make,
        reserve_units,
        reserve_pantry,
    )
}

/// Run the home and away supper on an already-staged private economy clone.
/// `original_places` must hold the pre-supper places so parallel retry restores identically to [`run_supper`].
///
/// # Errors
/// Rejects a missing, repeated or stale meal boundary and invalid recipient or stock state;
/// on error the caller must discard `state`.
pub fn run_supper_staged(
    rules: &Rules,
    state: &mut EconomyState,
    original_places: &[PlaceState],
    date: Date,
    latitudes: &BTreeMap<String, i32>,
) -> Result<(DailyConsumptionLedger, Vec<daily_ledger::Segment>), DataError> {
    run_supper_inner(rules, state, Some(original_places), date, latitudes)
}

/// Run the home and away supper as one atomic economy transaction.
/// Returns the household meal ledger and, for each place, its hours since noon, its meal and its keeping work (CK-792).
/// # Errors
/// Rejects a missing, repeated or stale meal boundary and invalid recipient or stock state.
pub fn run_supper(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    latitudes: &BTreeMap<String, i32>,
) -> Result<(DailyConsumptionLedger, Vec<daily_ledger::Segment>), DataError> {
    run_supper_inner(rules, state, None, date, latitudes)
}

#[expect(
    clippy::too_many_lines,
    reason = "The supper boundary validates saved noon prices, stages, and intervals before running consumption."
)]
pub(crate) fn run_supper_inner(
    rules: &Rules,
    state: &mut EconomyState,
    original_places: Option<&[PlaceState]>,
    date: Date,
    latitudes: &BTreeMap<String, i32>,
) -> Result<(DailyConsumptionLedger, Vec<daily_ledger::Segment>), DataError> {
    let invalid = || {
        missing_data(
            "supper.boundary".into(),
            "missing, repeated or stale supper",
        )
    };
    if original_places.is_some_and(|places| places.len() != state.places.len()) {
        return Err(invalid());
    }
    // The canonical state omits the reconstructed live market price cache.
    // The saved noon price row remains the meal's spending basis.
    if state
        .places
        .iter()
        .any(|place| place.prices_milli.len() != rules.goods.len())
    {
        let mut next = state.clone();
        rehydrate_market_prices(rules, &mut next)?;
        let result = run_supper(rules, &mut next, date, latitudes)?;
        *state = next;
        return Ok(result);
    }
    let hour = ck_sim::GameTime::from_date(date)
        .map_err(|_| invalid())?
        .hours();
    let pending = state.supper.pending.as_ref().ok_or_else(invalid)?;
    if pending.places.len() != state.places.len()
        || date.hour != 18
        || pending.noon.checked_add(6) != Some(hour)
        || state.supper.last_completed.is_some_and(|last| last >= hour)
    {
        return Err(invalid());
    }
    let mut prices = Vec::with_capacity(state.places.len());
    let mut stages = Vec::with_capacity(state.places.len());
    let any_stage = pending.places.values().any(|place| place.stage.is_some());
    for place in &state.places {
        let saved = pending.places.get(&place.id).ok_or_else(invalid)?;
        let mut row = saved.prices.clone();
        if row.len() != rules.goods.len() {
            return Err(invalid());
        }
        for (price, good) in row.iter_mut().zip(&rules.goods) {
            if *price == 0 {
                *price = good.base_price.checked_mul(1000).ok_or_else(invalid)?;
            }
        }
        prices.push(row);
        if any_stage {
            let mut live_assets =
                PlaceAssetStage::snapshot_for_book(place, &state.contracts).ok_or_else(invalid)?;
            live_assets
                .limit_to_remaining(saved.stage.as_ref().ok_or_else(invalid)?, place)
                .ok_or_else(invalid)?;
            stages.push(live_assets);
        }
    }
    let mut pantry_intervals = BTreeMap::new();
    for place in &state.places {
        let saved = pending.places.get(&place.id).ok_or_else(invalid)?;
        saved
            .interval(total_stored_goods(rules, place)?)
            .ok_or_else(|| {
                missing_data(
                    "supper.interval".into(),
                    "noon and supper holdings do not reconcile",
                )
            })?;
        pantry_intervals.insert(place.id.clone(), pantry_interval(rules, place, saved)?);
    }
    let mut segments = Vec::new();
    let (_, mut ledger) = if let Some(original_places) = original_places {
        run_consumption_phase_staged(
            rules,
            state,
            original_places,
            date,
            &prices,
            &BTreeMap::new(),
            latitudes,
            &BTreeMap::new(),
            Some(&mut segments),
            any_stage.then_some(stages),
            true,
            ConsumptionPhase::Supper,
        )?
    } else {
        run_consumption_phase(
            rules,
            state,
            date,
            &prices,
            &BTreeMap::new(),
            latitudes,
            &BTreeMap::new(),
            Some(&mut segments),
            any_stage.then_some(stages),
            true,
            ConsumptionPhase::Supper,
        )?
    };
    ledger.pantry_intervals = pantry_intervals;
    Ok((ledger, segments))
}
