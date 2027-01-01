//! Daily economy entry points, climate inputs and ordered production replay.

use super::{
    BTreeMap, DataError, Date, EconomyState, LandCounts, NearbyPlace, PlaceProductionLedger,
    PlaceState, ProductionLedger, Rules, daily_stage, fuel, missing_data, population,
    run_daily_economy_impl,
};

/// Run a noon-to-noon economy day, including trade hours and supper.
/// Use the noon entry point in a caller that drives its own hourly ticks.
///
/// # Errors
/// Returns the first named production or consumption data error and leaves `state` unchanged.
pub fn run_daily_economy(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
) -> Result<ProductionLedger, DataError> {
    run_daily_economy_with_quality(rules, state, date, &BTreeMap::new())
}

/// Run only the noon phase for callers which own the hourly clock.
/// # Errors
/// Returns a named data error without changing the economy.
pub fn run_noon_economy(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
) -> Result<ProductionLedger, DataError> {
    run_daily_economy_with_climate(
        rules,
        state,
        date,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
}

/// Daily economy tick with the map-derived farmland quality for each place.
///
/// # Errors
/// Returns the first named production or consumption data error and leaves `state` unchanged.
pub fn run_daily_economy_with_quality(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
) -> Result<ProductionLedger, DataError> {
    run_daily_economy_with_context(
        rules,
        state,
        date,
        quality_by_place,
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
}

/// Daily economy tick with map-derived farmland quality, natural shelter and neighbour order.
///
/// # Errors
/// Returns the first named production, consumption, demographic, or checked-arithmetic data error and leaves `state` unchanged.
pub fn run_daily_economy_with_context(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
) -> Result<ProductionLedger, DataError> {
    run_daily_economy_with_floors(
        rules,
        state,
        date,
        quality_by_place,
        shelter_by_place,
        nearby_by_place,
        &BTreeMap::new(),
    )
}

/// Daily economy with live-character floors by place and stable pop slot.
/// # Errors
/// Returns the first data error without changing the economy.
pub fn run_daily_economy_with_floors(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    floors: &BTreeMap<(String, usize), u64>,
) -> Result<ProductionLedger, DataError> {
    run_daily_economy_with_land(
        rules,
        state,
        date,
        quality_by_place,
        shelter_by_place,
        nearby_by_place,
        floors,
        &BTreeMap::new(),
    )
}

/// Daily economy with live-character floors and each place's land counts: where a place has them, its buildings look at their
/// levels on the 1st and move at most one level a month (CK-409). A place with no land counts does not switch.
/// # Errors
/// Returns the first data error without changing the economy.
#[expect(
    clippy::too_many_arguments,
    reason = "The daily step takes each place's map-derived inputs and the characters' floors."
)]
pub fn run_daily_economy_with_land(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    floors: &BTreeMap<(String, usize), u64>,
    land_by_place: &BTreeMap<String, LandCounts>,
) -> Result<ProductionLedger, DataError> {
    run_daily_economy_with_trade_neighbours(
        rules,
        state,
        date,
        quality_by_place,
        shelter_by_place,
        nearby_by_place,
        floors,
        land_by_place,
        &BTreeMap::new(),
    )
}

/// Daily economy with direct trade between the supplied neighbouring places.
/// # Errors
/// Returns the first data error without changing the economy.
#[expect(
    clippy::too_many_arguments,
    reason = "The daily step needs the separate map-derived trade and recruitment tables."
)]
pub fn run_daily_economy_with_trade_neighbours(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    floors: &BTreeMap<(String, usize), u64>,
    land_by_place: &BTreeMap<String, LandCounts>,
    trade_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
) -> Result<ProductionLedger, DataError> {
    run_daily_economy_with_degree_hours(
        rules,
        state,
        date,
        quality_by_place,
        shelter_by_place,
        nearby_by_place,
        floors,
        land_by_place,
        trade_by_place,
        &BTreeMap::new(),
    )
}

/// Set opening cold coverage from the fuel held for the first day's survival need.
///
/// # Errors
/// Rejects invalid fuel data or arithmetic overflow without changing the state.
pub fn initialize_cold_coverage(
    rules: &Rules,
    state: &mut EconomyState,
    degree_hours: &BTreeMap<String, u64>,
) -> Result<(), DataError> {
    let coverage = state
        .places
        .iter()
        .map(|place| {
            let hours = *degree_hours.get(&place.id).unwrap_or(&0);
            place
                .pops
                .iter()
                .map(|pop| fuel::initial_cold_coverage(rules, pop, hours))
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (place, rows) in state.places.iter_mut().zip(coverage) {
        for (pop, value) in place.pops.iter_mut().zip(rows) {
            pop.cold_state.cover_pm = value;
        }
    }
    Ok(())
}

/// Run a whole economy day with each place's noon-to-noon heating degree-hours.
/// The date supplies the calendar day; the first tick runs at noon.
///
/// # Errors
/// Returns a named error from the noon transaction, supper or a later trade hour.
/// A successfully committed noon stands if a later phase fails.
#[expect(
    clippy::too_many_arguments,
    reason = "The daily step receives independent map and weather tables."
)]
pub fn run_daily_economy_with_degree_hours(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    floors: &BTreeMap<(String, usize), u64>,
    land_by_place: &BTreeMap<String, LandCounts>,
    trade_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    degree_hours: &BTreeMap<String, u64>,
) -> Result<ProductionLedger, DataError> {
    let date = Date { hour: 12, ..date };
    let mut ledger = run_daily_economy_impl(
        rules,
        state,
        date,
        quality_by_place,
        shelter_by_place,
        nearby_by_place,
        floors,
        land_by_place,
        trade_by_place,
        degree_hours,
        &BTreeMap::new(),
        None,
    )?;
    let noon = ck_sim::GameTime::from_date(date)
        .map_err(|_| missing_data("supper.clock".into(), "invalid noon"))?
        .hours();
    for offset in 0..24 {
        let time = noon
            .checked_add(offset)
            .ok_or_else(|| missing_data("supper.clock".into(), "day exceeds clock"))?;
        if time > crate::trade::last_hour() {
            break;
        }
        let hour = ck_sim::GameTime::from_hours(time)
            .date()
            .map_err(|_| missing_data("supper.clock".into(), "day exceeds calendar"))?;
        if hour.hour == 18 {
            let (meal, segments) = super::run_supper(rules, state, hour, &BTreeMap::new())?;
            ledger.supper_consumption = Some(meal);
            ledger.supper_segments = segments;
        }
        super::run_trade_hour_with_quality(rules, state, hour, quality_by_place)?;
    }
    Ok(ledger)
}

/// Run only the noon economy with degree-hours and geographic latitude by place.
///
/// # Errors
/// Returns a data error without changing the state if the daily step fails.
#[expect(
    clippy::too_many_arguments,
    reason = "The daily step receives independent geographic and weather tables."
)]
pub fn run_daily_economy_with_climate(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    floors: &BTreeMap<(String, usize), u64>,
    land_by_place: &BTreeMap<String, LandCounts>,
    trade_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
) -> Result<ProductionLedger, DataError> {
    run_daily_economy_impl(
        rules,
        state,
        date,
        quality_by_place,
        shelter_by_place,
        nearby_by_place,
        floors,
        land_by_place,
        trade_by_place,
        degree_hours,
        latitudes,
        None,
    )
}

// Work inside one place may finish after an earlier checked world addition would
// fail. Replay every successful building before observing the place's later error.
pub(super) struct OrderedProduction<T> {
    pub(super) parts: Vec<PlaceProductionLedger>,
    pub(super) outcome: Result<T, DataError>,
}

pub(super) fn replay_ordered_production<T>(
    ledger: &mut ProductionLedger,
    place: usize,
    staged: OrderedProduction<T>,
) -> Result<T, DataError> {
    for part in &staged.parts {
        daily_stage::add_production(ledger, place, part)?;
    }
    staged.outcome
}

/// Inputs for the joint daily economy and demographic plans.
pub struct JointDailyInputs<'a> {
    /// Named census by place and pop.
    pub named: &'a BTreeMap<String, Vec<population::Population>>,
    /// Map-derived farmland quality.
    pub quality: &'a BTreeMap<String, crate::FarmlandQuality>,
    /// Natural shelter by place.
    pub shelter: &'a BTreeMap<String, u64>,
    /// Recruitment neighbours.
    pub recruitment: &'a BTreeMap<String, Vec<NearbyPlace>>,
    /// Disease travel neighbours.
    pub disease_neighbours: &'a BTreeMap<String, Vec<NearbyPlace>>,
    /// Direct map-position neighbours for sea spread.
    pub disease_sea_neighbours: &'a BTreeMap<String, Vec<NearbyPlace>>,
    /// Land and sea access.
    pub land: &'a BTreeMap<String, LandCounts>,
    /// Direct trade neighbours.
    pub trade: &'a BTreeMap<String, Vec<NearbyPlace>>,
    /// Full-day heating degree-hours.
    pub degree_hours: &'a BTreeMap<String, u64>,
    /// Geographic latitude in ten-thousandths of a degree by place.
    pub latitudes: &'a BTreeMap<String, i32>,
    /// Master random seed.
    pub seed: u64,
    /// Whether religious marriage limits are enforced.
    pub marriage_law: bool,
    /// The ground that animals can reach today, as the weather of the last hour before noon leaves it (CK-886).
    pub grazing: &'a crate::grazing::GrazingAccess,
}

/// Run noon needs, monthly hiring, prior-meal health and the joint demographic plans.
///
/// # Errors
/// Rejects invalid inputs or failed transitions without changing the world.
pub fn run_joint_daily_economy(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    input: &JointDailyInputs<'_>,
) -> Result<ProductionLedger, DataError> {
    run_daily_economy_impl(
        rules,
        state,
        date,
        input.quality,
        input.shelter,
        input.recruitment,
        &BTreeMap::new(),
        input.land,
        input.trade,
        input.degree_hours,
        input.latitudes,
        Some(input),
    )
}

pub(super) fn record_degree_hours(
    place: &mut PlaceState,
    first_of_month: bool,
    daily: u64,
) -> Result<(), DataError> {
    if place.dh_months.len() != 12 || place.dh_month_days.len() != 12 {
        return Err(missing_data(
            format!("places.{}.fuel.dh_months", place.id),
            "expected twelve completed months",
        ));
    }
    let roll = first_of_month && place.dh_days_now != 0;
    let current = if roll { 0 } else { place.dh_month_now };
    let next = current.checked_add(daily).ok_or_else(|| {
        missing_data(
            format!("places.{}.fuel.dh_month_now", place.id),
            "degree-hours overflow",
        )
    })?;
    let days = if roll { 0 } else { place.dh_days_now };
    let days = days.checked_add(1).ok_or_else(|| {
        missing_data(
            format!("places.{}.fuel.dh_days_now", place.id),
            "day count overflow",
        )
    })?;
    if roll {
        place.dh_months.rotate_left(1);
        place.dh_months[11] = place.dh_month_now;
        place.dh_month_days.rotate_left(1);
        place.dh_month_days[11] = place.dh_days_now;
    }
    place.dh_month_now = next;
    place.dh_days_now = days;
    Ok(())
}
