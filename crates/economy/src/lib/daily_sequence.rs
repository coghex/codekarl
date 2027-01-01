//! Order and transaction boundaries of the daily economy step.

use super::{
    BTreeMap, DataError, Date, EconomyState, IndexedParallelIterator, IntoParallelIterator,
    IntoParallelRefIterator, IntoParallelRefMutIterator, JointDailyInputs, LandCounts, NearbyPlace,
    OrderedProduction, ParallelIterator, PlaceProductionLedger, PlaceState, ProductionLedger,
    Rules, body, building_condition, building_job_pools, clientship, condition_start, contracts,
    culture_goods, culture_populations, daily_ledger, daily_production, daily_recipe, daily_stage,
    days_in_month, diet_rows, evening_keeping, fuel, good_market, missing_data, monthly_production,
    ore_claims, place_demography, place_hiring, place_hour, population,
    reconcile_intervening_stock, record_degree_hours, record_trial_contacts,
    record_workshop_owners, rehydrate_market_prices, replay_ordered_production, security, spoilage,
    status, swap, switching, to_order, total_herds, total_stored_goods, trade,
    update_daily_prices_at, upkeep, working_method_levels, workshop_earnings,
};

use super::daily_consumption::{ConsumptionError, run_noon_consumption_in_transaction};
use crate::food_lots::{FoodLots, FoodStore};

#[cfg(test)]
#[path = "daily_sequence_transaction_tests.rs"]
mod transaction_tests;

#[expect(
    clippy::too_many_arguments,
    reason = "The daily driver forwards the same captured inputs through a possible replay."
)]
pub(super) fn run_daily_economy_impl(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    _floors: &BTreeMap<(String, usize), u64>,
    land_by_place: &BTreeMap<String, LandCounts>,
    trade_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    joint: Option<&JointDailyInputs<'_>>,
) -> Result<ProductionLedger, DataError> {
    // The caller owns the pre-noon economy until an attempt commits. All prefix
    // changes (including market/contract settlement and trade counters) live in
    // the attempt; the same ordered work, dates and seed can be replayed. The
    // shared supply cache memoizes content-keyed results, so cache warmth does
    // not change the replay's result.
    with_consumption_retry(|parallel| {
        run_daily_economy_attempt(
            rules,
            state,
            date,
            quality_by_place,
            shelter_by_place,
            nearby_by_place,
            land_by_place,
            trade_by_place,
            degree_hours,
            latitudes,
            joint,
            parallel,
        )
    })
}

pub(super) fn with_consumption_retry<T>(
    mut attempt: impl FnMut(bool) -> Result<T, ConsumptionError>,
) -> Result<T, DataError> {
    match attempt(true) {
        Err(ConsumptionError::Retry) => {
            // The failed attempt has returned and dropped all of its private
            // state; rebuild it once, with Pass 1 forced to run in serial order.
            attempt(false).map_err(ConsumptionError::data)
        }
        result => result.map_err(ConsumptionError::data),
    }
}

/// Make the one private daily attempt, preserving all saved and transient fields.
fn stage_daily_state(state: &EconomyState) -> EconomyState {
    EconomyState {
        supper: state.supper.clone(),
        contracts: state.contracts.clone(),
        culture_goods: state.culture_goods.clone(),
        culture_samples: state.culture_samples.clone(),
        places: if state.places.len() <= 1 {
            state.places.clone()
        } else {
            state.places.par_iter().cloned().collect()
        },
        trade: state.trade.clone(),
        waters: state.waters.clone(),
        next_pop_serial: state.next_pop_serial,
        provisional_opening: state.provisional_opening,
        opening_peasant_reservations: state.opening_peasant_reservations.clone(),
    }
}

/// Give the traders each place's reconciled closing stock as its market report until the next noon closes (CK-653).
fn refresh_reports_at_close(
    rules: &Rules,
    next: &mut EconomyState,
    ledger: &ProductionLedger,
) -> Result<(), DataError> {
    let closing: Vec<&[u64]> = ledger
        .places
        .iter()
        .map(|place| place.stock_after.as_slice())
        .collect();
    crate::trade_data::refresh_market_reports(rules, &mut next.places, &closing)
}

/// Install the whole successful attempt before releasing its displaced originals.
/// No mark of a resumed building outlives its noon, whether or not the month's hiring read it (CK-713).
pub(super) fn forget_resumes(places: &mut [PlaceState]) {
    for building in places.iter_mut().flat_map(|place| &mut place.buildings) {
        building.resumed = false;
    }
}

fn commit_daily_state(state: &mut EconomyState, mut next: EconomyState) {
    forget_resumes(&mut next.places);
    // The homes' answer of the morning ends with the day (CK-809).
    next.places.iter_mut().for_each(fuel::after_homes::forget);
    next.places.iter_mut().for_each(crate::stored_feed::forget);
    let displaced = std::mem::replace(state, next);
    if displaced.places.len() <= 1 {
        drop(displaced);
    } else {
        // The pool joins all place destruction here. The remaining displaced
        // fields are dropped at this scope's end, before returning the ledger.
        displaced.places.into_par_iter().for_each(drop);
    }
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The daily phase combines production, consumption and the selected demographic path."
)]
fn run_daily_economy_attempt(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    land_by_place: &BTreeMap<String, LandCounts>,
    trade_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    joint: Option<&JointDailyInputs<'_>>,
    parallel_consumption: bool,
) -> Result<ProductionLedger, ConsumptionError> {
    // A place without a figure of its own counts as average ground.
    let scale = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    if let Some(input) = joint {
        for place in &state.places {
            if input
                .named
                .get(&place.id)
                .is_none_or(|rows| rows.len() != place.pops.len())
            {
                return Err(missing_data(
                    "demography.named".into(),
                    "place census dimensions do not match",
                )
                .into());
            }
        }
    }
    let mut next = stage_daily_state(state);
    crate::boat_wear::fill_ways(rules, land_by_place, &mut next)?;
    crate::local_tools::fill(rules, land_by_place, &mut next);
    // Before anything else can change who works where.
    for place in &mut next.places {
        record_workshop_owners(place)?;
    }
    let mut spoilage_segments = Vec::with_capacity(next.places.len());
    let mut spoilage_entries = Vec::with_capacity(next.places.len());
    for place in &mut next.places {
        let opening = total_stored_goods(rules, place)?;
        let losses = spoilage::spoil_place(rules, place, &mut next.contracts)?;
        crate::food_plan::renew(rules, place, &next.contracts)?;
        let closing = total_stored_goods(rules, place)?;
        let segment = daily_ledger::Segment {
            phase: daily_ledger::Phase::Spoilage,
            opening,
            entered: BTreeMap::new(),
            left: BTreeMap::from([("spoiled".into(), losses.measured)]),
            closing,
        };
        if !segment.reconciles() {
            return Err(missing_data(
                "ledger.spoilage".into(),
                "spoilage stock does not reconcile",
            )
            .into());
        }
        let mut entries = Vec::new();
        for (holding, good, amount) in losses.stores {
            entries.push(daily_ledger::SpoilageEntry {
                holding: daily_ledger::SpoilageHolding::Store(holding),
                good,
                amount,
                fraction: None,
            });
        }
        for (pop, good, amount) in losses.pop_pantries {
            entries.push(daily_ledger::SpoilageEntry {
                holding: daily_ledger::SpoilageHolding::PopPantry(pop),
                good,
                amount,
                fraction: None,
            });
        }
        for (building, loss) in losses.building_pantries {
            entries.push(daily_ledger::SpoilageEntry {
                holding: daily_ledger::SpoilageHolding::BuildingPantry(building),
                good: loss.good,
                amount: loss.milli,
                fraction: loss.fraction,
            });
        }
        entries.extend(losses.travelling);
        spoilage_segments.push(segment);
        spoilage_entries.push(entries);
    }
    if date.day == 1 {
        let results: Vec<_> = next
            .places
            .par_iter_mut()
            .map(|place| status::sample_place(rules, place, &next.contracts))
            .collect();
        for result in results {
            result?;
        }
        security::sample_world(rules, &mut next, (date.year, date.month), nearby_by_place)?;
    }
    if next
        .places
        .iter()
        .any(|place| place.prices_milli.len() != rules.goods.len())
    {
        rehydrate_market_prices(rules, &mut next)?;
    }
    if date.day == 1 {
        let populations = culture_populations(&next)?;
        let rates: Vec<u16> = rules.goods.iter().map(|good| good.learn_pm).collect();
        let prices: Vec<u64> = rules.goods.iter().map(|good| good.base_price).collect();
        for (culture, entries) in &mut next.culture_goods {
            let sample = next.culture_samples.entry(culture.clone()).or_default();
            culture_goods::advance(
                entries,
                sample,
                *populations.get(culture).unwrap_or(&0),
                (date.year, date.month),
                &rates,
                &prices,
                rules.goods_foundation.drift_pm,
                rules.goods_foundation.floor_pm,
                rules.goods_foundation.ceiling_pm,
            )
            .ok_or_else(|| {
                missing_data(
                    format!("culture_goods.{culture}"),
                    "invalid culture goods state",
                )
            })?;
        }
    }
    let now = ck_sim::GameTime::from_date(date)
        .map_err(|_| {
            missing_data(
                "calendar.date".to_owned(),
                "the date is outside the calendar",
            )
        })?
        .hours();
    if !next.culture_goods.is_empty() {
        let mut markets: Vec<_> = next
            .places
            .iter()
            .map(|place| place.market.clone())
            .collect();
        good_market::advance_markets(rules, &next, &mut markets, now)
            .ok_or_else(|| missing_data("market.snapshot".into(), "invalid market signals"))?;
        let price_results: Vec<Result<(), DataError>> = next
            .places
            .par_iter_mut()
            .zip(markets)
            .map(|(place, market)| {
                if place.prices_milli.len() != rules.goods.len()
                    || place.price_drift_carries.len() != rules.goods.len()
                {
                    return Err(missing_data(
                        "market.prices".into(),
                        "good dimension mismatch",
                    ));
                }
                if place.month_opening_prices_milli.len() != rules.goods.len() {
                    place.month_opening_prices_milli = rules
                        .goods
                        .iter()
                        .map(|good| good.base_price.checked_mul(1000))
                        .collect::<Option<_>>()
                        .ok_or_else(|| {
                            missing_data("market.price".into(), "base price overflow")
                        })?;
                }
                for (index, good) in rules.goods.iter().enumerate() {
                    if let Some(entry) = market.0.get(
                        &u32::try_from(index)
                            .map_err(|_| missing_data("market.good".into(), "index overflow"))?,
                    ) {
                        place.prices_milli[index] = entry.price_milli;
                        place.price_drift_carries[index] = entry.drift_carry;
                        place.month_opening_prices_milli[index] = entry.month_opening_milli;
                    } else {
                        place.prices_milli[index] =
                            good.base_price.checked_mul(1000).ok_or_else(|| {
                                missing_data("market.price".into(), "base price overflow")
                            })?;
                        place.price_drift_carries[index] = 0;
                        place.month_opening_prices_milli[index] = place.prices_milli[index];
                    }
                }
                place.market = market;
                Ok(())
            })
            .collect();
        for result in price_results {
            result?;
        }
        culture_goods::accrue_daily_wanted(rules, &mut next, now).ok_or_else(|| {
            missing_data("culture_goods.wanted_year".into(), "invalid daily target")
        })?;
    }
    let day_prices: Vec<Vec<u64>> = next
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    place_hour::prepare_counters(&mut next, date);
    let rates_by_kind: BTreeMap<_, _> = rules
        .buildings
        .iter()
        .map(|definition| {
            (
                definition.id.clone(),
                daily_recipe::recipe_credit_rates(rules, definition),
            )
        })
        .collect();
    let comfort_results: Vec<Result<(), DataError>> = next
        .places
        .par_iter_mut()
        .map(|place| {
            place.supply_year = date.year;
            let refresh_food = date.day == 1 || place.month_food_reference.is_none();
            if date.day == 1 || place.month_opening_prices_milli.is_empty() {
                place
                    .month_opening_prices_milli
                    .clone_from(&place.prices_milli);
                for entry in place.market.0.values_mut() {
                    entry.month_opening_milli = entry.price_milli;
                }
            }
            if refresh_food {
                place.month_food_reference =
                    contracts::month_food_reference(rules, &place.month_opening_prices_milli);
            }
            record_degree_hours(
                place,
                date.day == 1,
                *degree_hours.get(&place.id).unwrap_or(&0),
            )?;
            let locks = contracts::PlaceEstateLocks::snapshot(place, &next.contracts)
                .ok_or_else(|| missing_data("fuel.estate".into(), "invalid estate locks"))?;
            fuel::assign_comfort_with_locks(rules, place, &locks)
        })
        .collect();
    for result in comfort_results {
        result?;
    }
    record_trial_contacts(rules, &mut next, date.year)?;
    // On day 1, run the pre-morning price step so closing payday settlement, counter rollover,
    // committed wage offers, and afternoon monthly hiring all share one consistent day-1 price
    // basis. On days 2..31, skip the duplicate pre-pass and step daily prices from the noon Book.
    if date.day == 1 {
        update_daily_prices_at(rules, &mut next, now, latitudes)?;
    } else {
        rules.validate("economy rules")?;
        if next.culture_goods.is_empty() {
            for place in &next.places {
                crate::validate_saved_prices_for_step(rules, place, false)?;
            }
        }
    }
    let committed_prices: Vec<Vec<u64>> = if date.day == 1 {
        next.places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect()
    } else {
        Vec::new()
    };
    // December's daily upkeep is complete; every level starts a new upkeep
    // year before payday forecasts, including levels that remain paused.
    if date.month == 1 && date.day == 1 {
        for place in &mut next.places {
            for building in &mut place.buildings {
                for record in &mut building.level_records {
                    record.upkeep_year.clear();
                }
            }
        }
    }
    let mut ledger = monthly_production(
        rules,
        &mut next,
        date,
        quality_by_place,
        Some((land_by_place, &day_prices)),
        joint.map_or(0, |input| input.seed),
    )?;
    if date.day != 1 {
        for place in &next.places {
            let mut part =
                PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
            part.stock_before = total_stored_goods(rules, place)?;
            part.stock_after.clone_from(&part.stock_before);
            part.herds_before = total_herds(place, rules.herd_species.len())?;
            part.herds_after.clone_from(&part.herds_before);
            ledger.places.push(part);
        }
    }
    // Pass 7a settles each place on a private estate snapshot. Merge those
    // estate changes in place order before the morning allocation.
    let structural_base = (date.day == 1).then(|| next.contracts.clone());
    let structural_months: Vec<Result<_, DataError>> = next
        .places
        .par_iter_mut()
        .zip(day_prices.par_iter())
        .map(|(place, prices)| {
            if date.day != 1 {
                for building in &mut place.buildings {
                    building
                        .condition
                        .production_value
                        .begin_day(date)
                        .map_err(|problem| missing_data("building.value_ring".into(), problem))?;
                }
                return Ok(None);
            }
            let mut local_book = structural_base
                .as_ref()
                .ok_or_else(|| missing_data("building.month".into(), "missing estate snapshot"))?
                .clone();
            let quality = quality_by_place.get(&place.id).unwrap_or(&scale);
            let month = crate::structural_month::structural_month(
                rules,
                place,
                &mut local_book,
                date,
                prices,
                quality,
                joint.map_or(0, |input| input.seed),
            )?;
            workshop_earnings::close_quarters(rules, place, date)?;
            Ok(Some((month, local_book)))
        })
        .collect();
    let structural_months = structural_months
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    // Attendance is sampled after the closing payday and before noon starts or collections.
    let mut mornings = Vec::with_capacity(next.places.len());
    let mut noon_locks = Vec::with_capacity(next.places.len());
    let mut daily_factors = Vec::with_capacity(next.places.len());
    let mut daily_tool_factors = Vec::with_capacity(next.places.len());
    let mut partial_segments = spoilage_segments
        .into_iter()
        .map(|segment| vec![segment])
        .collect::<Vec<_>>();
    if date.day == 1 {
        for (index, entry) in structural_months.into_iter().enumerate() {
            let payday = daily_ledger::payday_segment(&ledger.places[index]).ok_or_else(|| {
                missing_data(
                    "ledger.payday".into(),
                    "payday stock movements do not reconcile",
                )
            })?;
            let (month, local_book) = entry
                .ok_or_else(|| missing_data("building.month".into(), "missing structural month"))?;
            let base = structural_base
                .as_ref()
                .ok_or_else(|| missing_data("building.month".into(), "missing estate snapshot"))?;
            if &local_book != base {
                next.contracts
                    .merge_place_estate_changes(base, &local_book, &next.places[index].id)
                    .map_err(|problem| missing_data("building.month".into(), problem))?;
            }
            daily_stage::add_production(&mut ledger, index, &month.ledger)?;
            partial_segments[index].push(payday.joined(&month.segment).ok_or_else(|| {
                missing_data(
                    "building.month".into(),
                    "structural ledger boundary mismatch",
                )
            })?);
        }
        trade::give_freed_boats(rules, &mut next.places, &mut next.trade)?;
    }
    ledger.stock_before.fill(0);
    for (index, entry) in ledger.places.iter_mut().enumerate() {
        let segment = &partial_segments[index][0];
        entry.stock_before.clone_from(&segment.opening);
        entry.spoiled.clone_from(&segment.left["spoiled"]);
        for (good, (&opening, &spoiled)) in
            entry.stock_before.iter().zip(&entry.spoiled).enumerate()
        {
            ledger.stock_before[good] = ledger.stock_before[good]
                .checked_add(opening)
                .ok_or_else(|| missing_data("ledger.spoilage".into(), "world stock overflow"))?;
            ledger.spoiled[good] = ledger.spoiled[good]
                .checked_add(spoiled)
                .ok_or_else(|| missing_data("ledger.spoilage".into(), "world spoilage overflow"))?;
        }
    }
    let contracts = &next.contracts;
    let water_seed = next.waters.seed;
    let access = joint.map_or(crate::grazing::GrazingAccess::all_open(), |input| {
        input.grazing
    });
    // The grass is given out among the animals of the morning, at all places at once, because neighbours share the common ground
    // (CK-880). The animals that must be cut up for want of feed (CK-888) will be chosen after this, before the ordinary work.
    let grass = crate::common_grazing::allot(rules, &next.places, land_by_place, date, access)?;
    let morning: Vec<_> = next
        .places
        .par_iter_mut()
        .zip(grass)
        .enumerate()
        .map(|(index, (place, grass))| {
            let mut parts = Vec::new();
            let outcome = (|| -> Result<_, DataError> {
                let (today, crews) =
                    daily_production::sample_attendance_crews(place, date.day == 1)?;
                crate::workers_part::begin_day(rules, place, contracts, &day_prices[index], date)?;
                trade::count_days_away(place);
                let mut repair_days = vec![None; place.buildings.len()];
                for (building_index, slot) in repair_days.iter_mut().enumerate() {
                    let building = &mut place.buildings[building_index];
                    let repairs = building
                        .condition
                        .repair_intent
                        .as_ref()
                        .is_some_and(|intent| intent.plan.is_some());
                    let digs = !rules.dug_goods.is_empty()
                        && rules
                            .buildings
                            .iter()
                            .any(|kind| kind.digs && kind.id == building.kind);
                    if !repairs && !digs {
                        continue;
                    }
                    let definition = rules
                        .buildings
                        .iter()
                        .find(|kind| kind.id == building.kind)
                        .ok_or_else(|| {
                            missing_data("building.repair_work".into(), "unknown building")
                        })?;
                    let active = working_method_levels(building)?;
                    let pools = building_job_pools(definition, building)?;
                    let staffed = daily_production::pooled_effective_days(
                        u32::try_from(building_index).map_err(|_| {
                            missing_data("building.repair_work".into(), "building index overflow")
                        })?,
                        &pools,
                        &today,
                    )
                    .ok_or_else(|| {
                        missing_data("building.repair_work".into(), "invalid staffing")
                    })?;
                    let days = days_in_month(date.year, date.month).map_err(|_| {
                        missing_data("building.repair_work".into(), "invalid month")
                    })?;
                    let producers =
                        building_condition::producer_pool_indices(definition, &active, &pools);
                    if digs {
                        building.digging.start_morning(
                            producers.iter().map(|&pool| staffed[pool]).sum(),
                            rules.digging_limit_pm.into(),
                            date.day == 1,
                        );
                    }
                    if !repairs && building.digging.owed == 0 {
                        continue;
                    }
                    let mut left = building_condition::take_daily_repair_work(
                        definition, building, &pools, &staffed, days,
                    )?;
                    if building.digging.repay(&producers, &mut left) || repairs {
                        *slot = Some(left);
                    }
                }
                // The homes are asked once, before any work, for the day's work and for its looks (CK-809).
                let looked = crate::look_days::weighed_today(rules, place, date)?;
                let asked = fuel::after_homes::to_ask(rules, place, &looked);
                if asked.contains(&true) {
                    let locks = contracts::PlaceEstateLocks::snapshot(place, contracts)
                        .ok_or_else(|| {
                            missing_data("fuel.after_homes".into(), "invalid estate locks")
                        })?;
                    let prices = &day_prices[index];
                    fuel::after_homes::ask_in_the_morning(
                        rules, place, &asked, &locks, date.year, prices,
                    )?;
                }
                let has_repair = repair_days.iter().any(Option::is_some);
                to_order::note_rooms(place)?;
                let mut morning = daily_stage::PlaceMorning::plan(
                    rules,
                    place,
                    contracts,
                    &day_prices[index],
                    date,
                    &today,
                    &crews,
                    has_repair.then_some(repair_days.as_slice()),
                )?;
                let plans = &mut morning.plans;
                let mut stock = plans
                    .iter()
                    .map(|plan| plan.recipes.reservation.stock.clone())
                    .collect::<Vec<_>>();
                let mut pantry = plans
                    .iter()
                    .map(|plan| plan.recipes.reservation.pantry_milli.clone())
                    .collect::<Vec<_>>();
                let waters = place.waters.clone();
                let estate = contracts::PlaceEstateLocks::before_parts(place, contracts)
                    .ok_or_else(|| {
                        missing_data("production.estate".into(), "invalid estate locks")
                    })?;
                let mut tool_rows = Vec::with_capacity(place.buildings.len());
                let mut tool_factors = Vec::with_capacity(place.buildings.len());
                let mut other_rows = Vec::with_capacity(place.buildings.len());
                let mut cutting_speeds = Vec::with_capacity(place.buildings.len());
                let mut opened = vec![0_u64; rules.goods.len()];
                for (building_index, plan) in plans.iter_mut().enumerate() {
                    let definition = rules
                        .buildings
                        .iter()
                        .find(|kind| kind.id == place.buildings[building_index].kind)
                        .ok_or_else(|| {
                            missing_data("production.building".into(), "unknown building kind")
                        })?;
                    let estate_rows = (0..rules.goods.len())
                        .map(|good| {
                            estate.building_good_split(building_index, u32::try_from(good).ok()?)
                        })
                        .collect::<Option<Vec<_>>>()
                        .ok_or_else(|| {
                            missing_data("production.estate".into(), "invalid building locks")
                        })?;
                    let scales = body::production_factors(
                        rules,
                        place,
                        building_index,
                        &building_job_pools(definition, &place.buildings[building_index])?,
                        &crews,
                    )
                    .ok_or_else(|| {
                        missing_data("production.strength".into(), "strength factor overflow")
                    })?;
                    let building_day = daily_stage::RawBuildingDay {
                        rules,
                        definition,
                        waters: &waters,
                        seed: water_seed,
                        place: &place.id,
                        building_index,
                        date,
                        quality_pm: quality_by_place.get(&place.id).unwrap_or(&scale),
                        prices: &day_prices[index],
                        today: &today,
                        scales: &scales,
                        reserved_stock: &stock[building_index],
                        reserved_pantry_milli: &pantry[building_index],
                        locks: &estate_rows,
                    };
                    let exact = repair_days[building_index].as_deref();
                    let building = &mut place.buildings[building_index];
                    let spare = plan.recipes.spare_fuel.as_ref();
                    let fuel = fuel::after_homes::held(rules, building, spare);
                    let prepared = building_day.prepare_daily_inputs(building, exact)?;
                    let cutters = plan.cutters(definition, building);
                    let nothing = ck_sim::exact_ratio::ExactRatio::default();
                    let mut request = upkeep::ProductionToolRequest {
                        prices: &day_prices[index],
                        reserved: &stock[building_index],
                        reserved_pantry: &pantry[building_index],
                        locks: &estate_rows,
                        needs_milli: &prepared.tool_needs_milli,
                        output_value_milli: &nothing,
                        working: &prepared.uses.working,
                        iron_first: prepared.uses.shears_in(date.month),
                    };
                    let output_value;
                    if upkeep::tools_compete(rules, building, &request)? {
                        output_value = building_day.chooser_output_value(
                            building,
                            exact,
                            &prepared.other_factors_pm,
                            plan,
                        )?;
                        request.output_value_milli = &output_value;
                    }
                    let allocation =
                        upkeep::allocate_building_production_tools(rules, building, &request)?;
                    // The day's upkeep and tools come out of the wood they claim, not out of the boiler's (CK-809).
                    let spare = plan.recipes.spare_fuel.as_ref();
                    let now = fuel::after_homes::held(rules, building, spare);
                    fuel::after_homes::spend_upkeep(plan.recipes.spare_fuel.as_mut(), &fuel, &now);
                    if let Some(butchers) = &mut plan.butchers {
                        let spare = butchers.spare_fuel.as_mut();
                        fuel::after_homes::spend_upkeep(spare, &fuel, &now);
                    }
                    let speeds = upkeep::cutting_speeds(&cutters, &allocation.effective);
                    for worn in [&prepared.opened, &allocation.opened] {
                        workshop_earnings::materials(rules, building, worn, &day_prices[index])?;
                    }
                    for ((total, &other), &tool) in opened
                        .iter_mut()
                        .zip(&prepared.opened)
                        .zip(&allocation.opened)
                    {
                        *total = total
                            .checked_add(other)
                            .and_then(|n| n.checked_add(tool))
                            .ok_or_else(|| {
                                missing_data("production.tools".into(), "opening overflow")
                            })?;
                    }
                    let exact = |factor: &ck_sim::exact_ratio::ExactRatio| {
                        crate::fractions::Fraction::from_nonnegative_rational(factor).ok_or_else(
                            || missing_data("production.tools".into(), "invalid tool factor"),
                        )
                    };
                    let factors = allocation
                        .effective
                        .iter()
                        .map(|tool| exact(&tool.factor))
                        .collect::<Result<Vec<_>, _>>()?;
                    cutting_speeds.push(speeds.iter().map(exact).collect::<Result<Vec<_>, _>>()?);
                    if plan.workshop.is_some() {
                        plan.slow_to_tools(
                            rules,
                            building,
                            &day_prices[index],
                            date.month,
                            &factors,
                        )?;
                        stock[building_index].clone_from(&plan.recipes.reservation.stock);
                        pantry[building_index].clone_from(&plan.recipes.reservation.pantry_milli);
                    }
                    tool_factors.push(factors);
                    tool_rows.push(allocation.effective);
                    other_rows.push(prepared.other_factors_pm);
                }
                // Butchers short of tools give back the animals that they cannot cut up today (CK-783).
                let again = morning.slow_butchers(
                    rules,
                    place,
                    &estate,
                    &day_prices[index],
                    &cutting_speeds,
                )?;
                let mut plans = morning.plans;
                for (building_index, _) in again.iter().enumerate().filter(|(_, again)| **again) {
                    let reservation = &plans[building_index].recipes.reservation;
                    stock[building_index].clone_from(&reservation.stock);
                    pantry[building_index].clone_from(&reservation.pantry_milli);
                }
                for (building, plan) in place.buildings.iter_mut().zip(&plans) {
                    let definition = rules.building_def(&building.kind).ok_or_else(|| {
                        missing_data("production.building".into(), "unknown building kind")
                    })?;
                    to_order::hold_planned(rules, definition, building, &plan.recipes)?;
                }
                let fed = daily_stage::feed_place(
                    rules,
                    place,
                    &mut plans,
                    grass,
                    (date, &day_prices[index]),
                    contracts,
                    &stock,
                )?;
                parts.push(fed.ledger);
                let contracts = fed.book.as_ref().unwrap_or(contracts);
                let raw = daily_stage::RawPlaceDay {
                    rules,
                    contracts,
                    waters: &waters,
                    seed: water_seed,
                    date,
                    quality_pm: quality_by_place.get(&place.id).unwrap_or(&scale),
                    prices: &day_prices[index],
                    today: &today,
                    crews: &crews,
                    reserved_stock: &stock,
                    reserved_pantry_milli: &pantry,
                };
                // Tools draw only unreserved stock, old units first, so they leave every reservation's split as it was. A
                // workshop that they slowed has already given back what it will not use (CK-657).
                let mut locks = raw.noon_locks(place)?;
                let mut result = raw.settle_after_prepared(
                    place,
                    has_repair.then_some(repair_days.as_slice()),
                    Some(&tool_rows),
                    Some(&opened),
                    Some(&other_rows),
                )?;
                result
                    .ledger
                    .add_feed(&fed.opened)
                    .ok_or_else(|| missing_data("ledger.feed".into(), "opened feed overflow"))?;
                let mut raw_segment =
                    daily_ledger::production_segment(daily_ledger::Phase::Raw, &result.ledger)
                        .ok_or_else(|| {
                            missing_data(
                                "ledger.raw".into(),
                                "raw stock movements do not reconcile",
                            )
                        })?;
                parts.push(result.ledger.clone());
                for (building_index, plan) in plans.iter_mut().enumerate() {
                    if !plan.has_herd {
                        continue;
                    }
                    let kind = place.buildings[building_index].kind.clone();
                    let _definition = rules
                        .buildings
                        .iter()
                        .find(|item| item.id == kind)
                        .ok_or_else(|| {
                            missing_data("production.building".into(), "unknown building kind")
                        })?;
                    let rates = rates_by_kind[&kind].as_ref().map_err(Clone::clone)?;
                    if let Some(herd) = plan.process_morning_herd_with_exact_tools(
                        rules,
                        place,
                        building_index,
                        &day_prices[index],
                        date.month,
                        &result.level_factors_pm[building_index],
                        &tool_factors[building_index],
                        rates,
                    )? {
                        let segment =
                            daily_ledger::production_segment(daily_ledger::Phase::Raw, &herd)
                                .ok_or_else(|| {
                                    missing_data(
                                        "ledger.herd".into(),
                                        "herd production does not reconcile",
                                    )
                                })?;
                        raw_segment = raw_segment.joined(&segment).ok_or_else(|| {
                            missing_data("ledger.herd".into(), "morning boundaries do not join")
                        })?;
                        parts.push(herd);
                    }
                }
                locks.hold_parts(place, &stock).ok_or_else(|| {
                    missing_data("production.estate".into(), "invalid workers' part")
                })?;
                Ok((
                    plans,
                    locks,
                    result.level_factors_pm,
                    tool_factors,
                    raw_segment,
                    fed.herds,
                ))
            })();
            OrderedProduction { parts, outcome }
        })
        .collect();
    for (index, staged) in morning.into_iter().enumerate() {
        let (plans, locks, factors, tool_factors, segment, starved) =
            replay_ordered_production(&mut ledger, index, staged)?;
        daily_stage::release_starved(&mut next.contracts, &next.places[index], &starved)?;
        partial_segments[index].push(segment);
        noon_locks.push(locks);
        daily_factors.push(factors);
        daily_tool_factors.push(tool_factors);
        mornings.push(plans);
    }
    if !next.culture_goods.is_empty() {
        good_market::admit_present(rules, &mut next, now)
            .ok_or_else(|| missing_data("market.presence".into(), "invalid market signals"))?;
    }
    // Each waiting job takes again what its trader has come to hold of what it lacks, before the exchange (11c.1, r5 3.4).
    // The food in the buildings is divided among its owners once, here, for the whole noon (CK-810).
    let cultures = &next.culture_goods;
    let waiting: Vec<Result<(daily_ledger::Segment, FoodLots), DataError>> = next
        .places
        .par_iter_mut()
        .zip(day_prices.par_iter())
        .zip(noon_locks.par_iter())
        .map(|((place, prices), locks)| {
            let before = total_stored_goods(rules, place)?;
            let latitude = latitudes.get(&place.id).copied();
            let mut store = FoodStore::now(rules, place, locks, prices, cultures, latitude)?;
            trade::take_waiting_with_locks(rules, place, prices, locks, &mut store)?;
            let taken = total_stored_goods(rules, place)?;
            let segment = daily_ledger::waiting_collection(before, taken).ok_or_else(|| {
                missing_data(
                    "ledger.waiting".into(),
                    "waiting collection increased held stock",
                )
            })?;
            Ok((segment, store.lots))
        })
        .collect();
    let mut food = Vec::with_capacity(next.places.len());
    for (index, result) in waiting.into_iter().enumerate() {
        let (segment, lots) = result?;
        partial_segments[index].push(segment);
        food.push(lots);
    }
    // The exchange uses moved prices; fuel uses the price as the day began.
    let noon_day =
        crate::market::NoonDay::new(rules, &next.places, date, land_by_place, quality_by_place)
            .with_food(food)
            .with_latitudes(latitudes);
    for (index, exchange) in swap::run_noon_exchange_traced(
        rules,
        &mut next,
        &day_prices,
        trade_by_place,
        now,
        Some(&noon_locks),
        Some(&noon_day),
    )?
    .into_iter()
    .enumerate()
    {
        if let Some(dug) = exchange.entered.get(crate::market::DUG) {
            ledger.places[index].add_dug(dug)?;
            for (total, units) in ledger.produced.iter_mut().zip(dug) {
                *total = total
                    .checked_add(*units)
                    .ok_or_else(|| missing_data("ledger.produced".into(), "production overflow"))?;
            }
        }
        let waiting = partial_segments[index]
            .pop()
            .ok_or_else(|| missing_data("ledger.market".into(), "waiting boundary missing"))?;
        partial_segments[index].push(waiting.joined(&exchange).ok_or_else(|| {
            missing_data(
                "ledger.market".into(),
                "waiting and exchange boundaries do not join",
            )
        })?);
    }
    if !next.culture_goods.is_empty() {
        good_market::admit_present(rules, &mut next, now)
            .ok_or_else(|| missing_data("market.presence".into(), "invalid market signals"))?;
    }
    // The market sits between raw production and processing; retain its net
    // stock movement in the existing monthly reconciliation fields.
    reconcile_intervening_stock(rules, &next, &mut ledger)?;
    let processing: Vec<OrderedProduction<_>> = next
        .places
        .par_iter_mut()
        .zip(mornings.par_iter_mut())
        .enumerate()
        .map(|(index, (place, plans))| {
            let mut parts = Vec::new();
            let outcome = (|| -> Result<_, DataError> {
                let mut evening = Vec::new();
                let opening = total_stored_goods(rules, place)?;
                let mut processing = daily_ledger::unchanged(
                    daily_ledger::Phase::Processing,
                    opening.clone(),
                    opening,
                )
                .ok_or_else(|| {
                    missing_data("ledger.processing".into(), "invalid processing opening")
                })?;
                // Before any other work, so that nothing takes the room in which its goods are to go.
                let milled = daily_stage::work_orders(
                    rules,
                    place,
                    plans,
                    &day_prices[index],
                    &daily_factors[index],
                    &daily_tool_factors[index],
                )?;
                for result in milled {
                    processing = join_processing(&processing, &result)?;
                    parts.push(result);
                }
                for (building_index, plan) in plans.iter_mut().enumerate() {
                    let kind = &place.buildings[building_index].kind;
                    let definition = rules
                        .buildings
                        .iter()
                        .find(|item| &item.id == kind)
                        .ok_or_else(|| {
                            missing_data("production.building".into(), "unknown building kind")
                        })?;
                    let idle = !daily_stage::has_process_input(
                        rules,
                        definition,
                        &place.buildings[building_index],
                        &plan.level_work,
                    ) && plan.recipes.recipes.is_empty()
                        && place.buildings[building_index]
                            .recipe_state
                            .work_in_hand
                            .is_empty();
                    if !idle {
                        let rates = rates_by_kind[kind].as_ref().map_err(Clone::clone)?;
                        let result = plan.process_reserved_with_exact_tools(
                            rules,
                            place,
                            building_index,
                            &day_prices[index],
                            date.month,
                            &daily_factors[index][building_index],
                            &daily_tool_factors[index][building_index],
                            rates,
                        )?;
                        processing = join_processing(&processing, &result)?;
                        parts.push(result);
                    }
                    evening.extend(evening_keeping::work_left(
                        rules,
                        &place.buildings[building_index],
                        building_index,
                        &plan.level_work,
                        &daily_factors[index][building_index],
                        &daily_tool_factors[index][building_index],
                    )?);
                }
                Ok((processing, evening))
            })();
            OrderedProduction { parts, outcome }
        })
        .collect();
    let mut evening = Vec::with_capacity(next.places.len());
    for (index, staged) in processing.into_iter().enumerate() {
        let (segment, rows) = replay_ordered_production(&mut ledger, index, staged)?;
        partial_segments[index].push(segment);
        evening.push(rows);
    }
    daily_stage::production_snapshots(&mut ledger)?;
    let (updated, contract_segments, contract_stages) =
        contracts::run_noon_stage_owned(rules, next, date, nearby_by_place, now)?;
    next = updated;
    for (index, segment) in contract_segments.into_iter().enumerate() {
        partial_segments[index].push(segment);
    }
    // Jobs start after the exchange and before eating; their hands worked this morning.
    let mut start_segments = Vec::with_capacity(next.places.len());
    for place in &mut next.places {
        let before = total_stored_goods(rules, place)?;
        let locks = contracts::PlaceEstateLocks::snapshot(place, &next.contracts)
            .ok_or_else(|| missing_data("trade.estate".into(), "invalid estate locks"))?;
        crate::food_plan::tell(rules, place, &locks);
        trade::start_ready_with_locks(rules, place, &mut next.trade, now, true, &locks)?;
        start_segments.push(
            daily_ledger::unchanged(
                daily_ledger::Phase::Consumption,
                before,
                total_stored_goods(rules, place)?,
            )
            .ok_or_else(|| {
                missing_data("ledger.starts".into(), "starting jobs changed held stock")
            })?,
        );
    }
    let mut consumption_segments = Vec::with_capacity(next.places.len());
    let (intake_pm, daily_consumption) = run_noon_consumption_in_transaction(
        rules,
        &mut next,
        date,
        &day_prices,
        degree_hours,
        latitudes,
        shelter_by_place,
        &mut consumption_segments,
        contract_stages,
        parallel_consumption,
    )?;
    next.supper.hand_evening(&next.places, evening)?;
    for (index, (start, consumption)) in
        start_segments.iter().zip(&consumption_segments).enumerate()
    {
        partial_segments[index].push(start.joined(consumption).ok_or_else(|| {
            missing_data(
                "ledger.consumption".into(),
                "job and consumption boundaries do not join",
            )
        })?);
    }
    let ore_holders = std::sync::Arc::new(
        ore_claims::standing_holders(&next.places, land_by_place).ok_or_else(|| {
            missing_data("switch.ore_claim".into(), "duplicate standing ore holder")
        })?,
    );

    let contracts = &next.contracts;
    let has_cultures = !next.culture_goods.is_empty();
    let switch_results: Vec<Result<(), DataError>> = next
        .places
        .par_iter_mut()
        .map(|place| {
            if fuel::after_homes::any_spare(place) {
                let locks = contracts::PlaceEstateLocks::snapshot(place, contracts)
                    .ok_or_else(|| missing_data("switch.estate".into(), "invalid estate locks"))?;
                let prices = place.month_opening_prices_milli.clone();
                fuel::after_homes::keep_for_the_looks(rules, place, &locks, date.year, &prices)?;
            }
            if let Some(land) = land_by_place.get(&place.id) {
                let mut land = land.clone();
                if let Some(reach) = &mut land.ore_reach {
                    reach.holders = std::sync::Arc::clone(&ore_holders);
                }
                switching::plan_place_switches(
                    rules,
                    place,
                    &land,
                    date,
                    joint.map_or(0, |input| input.seed),
                    latitudes.get(&place.id).copied().filter(|_| has_cultures),
                    contracts,
                )?;
            }
            Ok(())
        })
        .collect();
    for result in switch_results {
        result?;
    }
    if let Some(input) = joint {
        ledger.intake_pm = intake_pm;
        ledger.daily_consumption = Some(daily_consumption);
        if date.day == 1 {
            let segments = place_hiring::monthly_phase_traced(
                rules,
                &mut next,
                &mut ledger,
                &place_hiring::MonthlyInputs {
                    date,
                    named: input.named,
                    shelter: shelter_by_place,
                    nearby: nearby_by_place,
                    prices: &committed_prices,
                    quality: quality_by_place,
                    degree_hours,
                },
            )?;
            for (index, segment) in segments.into_iter().enumerate() {
                partial_segments[index].push(segment);
            }
        }
        let mut named = input.named.clone();
        for place in &next.places {
            let rows = named
                .get_mut(&place.id)
                .ok_or_else(|| missing_data("demography.named".into(), "place census missing"))?;
            if rows.len() > place.pops.len() {
                return Err(
                    missing_data("demography.named".into(), "too many pop censuses").into(),
                );
            }
            rows.resize(place.pops.len(), population::Population::default());
        }
        let when = ck_sim::GameTime::from_date(date)
            .map_err(|_| missing_data("calendar.date".into(), "date is outside the calendar"))?;
        let before_demography = next
            .places
            .iter()
            .map(|place| total_stored_goods(rules, place))
            .collect::<Result<Vec<_>, _>>()?;
        place_demography::apply_in_transaction(
            rules,
            &mut next,
            &place_demography::Inputs {
                named: &named,
                shelter: shelter_by_place,
                neighbours: input.disease_neighbours,
                quality: quality_by_place,
                sea_neighbours: input.disease_sea_neighbours,
                land: land_by_place,
                seed: input.seed,
                when,
                month: date.month,
                marriage_law: input.marriage_law,
            },
        )?;
        let sick_days: Vec<Result<(), DataError>> = next
            .places
            .par_iter_mut()
            .map(|place| trade::accumulate_sick_days(rules, place))
            .collect();
        for result in sick_days {
            result?;
        }
        clientship::release_finished_labour(&mut next)?;
        for (index, place) in next.places.iter().enumerate() {
            partial_segments[index].push(
                daily_ledger::unchanged(
                    daily_ledger::Phase::Demography,
                    before_demography[index].clone(),
                    total_stored_goods(rules, place)?,
                )
                .ok_or_else(|| {
                    missing_data("ledger.demography".into(), "demography changed held stock")
                })?,
            );
        }
        reconcile_intervening_stock(rules, &next, &mut ledger)?;
        daily_ledger::finish_day(
            &mut ledger,
            partial_segments,
            spoilage_entries,
            date.day == 1,
        )?;
        next.supper.finish_noon(rules, &next.places)?;
        refresh_reports_at_close(rules, &mut next, &ledger)?;
        commit_daily_state(state, next);
        return Ok(ledger);
    }
    ledger.intake_pm = intake_pm;
    ledger.daily_consumption = Some(daily_consumption);
    if date.day == 1 {
        let census = next
            .places
            .iter()
            .map(|place| {
                (
                    place.id.clone(),
                    vec![population::Population::default(); place.pops.len()],
                )
            })
            .collect();
        let segments = place_hiring::monthly_phase_traced(
            rules,
            &mut next,
            &mut ledger,
            &place_hiring::MonthlyInputs {
                date,
                named: &census,
                shelter: shelter_by_place,
                nearby: nearby_by_place,
                prices: &committed_prices,
                quality: quality_by_place,
                degree_hours,
            },
        )?;
        for (index, segment) in segments.into_iter().enumerate() {
            partial_segments[index].push(segment);
        }
    }
    let before_demography = next
        .places
        .iter()
        .map(|place| total_stored_goods(rules, place))
        .collect::<Result<Vec<_>, _>>()?;
    let onsets: Vec<Result<(), DataError>> = next
        .places
        .par_iter_mut()
        .map(|place| {
            condition_start::apply_genetic_onsets(rules, place)?;
            condition_start::apply_environmental_onsets(rules, place)?;
            condition_start::apply_food_onsets(rules, place)?;
            let named = vec![population::Population::default(); place.pops.len()];
            let lost = diet_rows::disability_day_in_place(rules, place, &named)?;
            let day = crate::vacated_jobs::Day {
                year: date.year,
                month: date.month,
                quality: quality_by_place.get(&place.id),
            };
            crate::vacated_jobs::fill_vacated_jobs(rules, place, &lost, &day, |_, _, _, _| 0)?;
            trade::accumulate_sick_days(rules, place)
        })
        .collect();
    for result in onsets {
        result?;
    }
    clientship::release_finished_labour(&mut next)?;
    for (index, place) in next.places.iter().enumerate() {
        partial_segments[index].push(
            daily_ledger::unchanged(
                daily_ledger::Phase::Demography,
                before_demography[index].clone(),
                total_stored_goods(rules, place)?,
            )
            .ok_or_else(|| {
                missing_data("ledger.demography".into(), "demography changed held stock")
            })?,
        );
    }
    reconcile_intervening_stock(rules, &next, &mut ledger)?;
    daily_ledger::finish_day(
        &mut ledger,
        partial_segments,
        spoilage_entries,
        date.day == 1,
    )?;
    next.supper.finish_noon(rules, &next.places)?;
    refresh_reports_at_close(rules, &mut next, &ledger)?;
    commit_daily_state(state, next);
    Ok(ledger)
}

/// The afternoon's stock movements of a place with those of one more building's work.
fn join_processing(
    processing: &daily_ledger::Segment,
    result: &PlaceProductionLedger,
) -> Result<daily_ledger::Segment, DataError> {
    let fail = |problem| missing_data("ledger.processing".into(), problem);
    let segment = daily_ledger::production_segment(daily_ledger::Phase::Processing, result)
        .ok_or_else(|| fail("processing stock movements do not reconcile"))?;
    processing
        .joined(&segment)
        .ok_or_else(|| fail("building processing boundaries do not join"))
}
