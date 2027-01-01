//! Starting-state entry points, location and opening fuel climate.

use super::{
    BTreeMap, DataError, Date, EconomyState, LandCounts, Rules, ScenarioEconomy, days_in_month,
    herd, missing_data, salt_asks, starting_state_with_payday,
};
use crate::choose::Ways;

/// One map location plus its already-derived usable and sea cell counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartLocation {
    /// Scenario-local location id.
    pub id: String,
    /// Economy-facing location kind key.
    pub kind: String,
    /// Authored location size.
    pub size: u8,
    /// Authored latitude in ten-thousandths of a degree, north positive.
    pub latitude_e4: i32,
    /// Derived land counts; never copied into the saved state.
    pub land: LandCounts,
}

/// Normal-year fuel climate prepared from the scenario's hourly temperatures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartFuelClimate {
    /// Twelve normal months, ordered oldest first at the scenario start.
    pub months: [u64; 12],
    /// Calendar lengths corresponding to the normal months.
    pub month_days: [u8; 12],
    /// Degree-hours accumulated before the start date in the current month.
    pub month_now: u64,
    /// Days already counted in the current month.
    pub days_now: u8,
    /// Number of calendar days in the normal year.
    pub year_days: u64,
}

/// Build the deterministic opening economy from authored scenario data.
///
/// The report names every resource cut and any authored level for which no
/// method had room. Employment is filled directly and has no monthly rate cap. `start_month` is also
/// the first payday's month; callers with a calendar date use [`starting_state_at`].
///
/// # Errors
/// Returns a source-qualified error for invalid rules, missing templates or checked arithmetic overflow.
pub fn starting_state(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start_month: u8,
) -> Result<(EconomyState, Vec<String>), DataError> {
    if !(1..=12).contains(&start_month) {
        return Err(missing_data("start_month".into(), "must be in 1..=12"));
    }
    starting_state_at(
        rules,
        data,
        locations,
        Date {
            year: 1,
            month: start_month,
            day: 1,
            hour: 0,
        },
    )
}

/// Builds the starting economy using the scenario's exact date for opening unpaid work.
///
/// # Errors
/// Returns a source-qualified error for an invalid date, invalid rules or failed initialization.
pub fn starting_state_at(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start: Date,
) -> Result<(EconomyState, Vec<String>), DataError> {
    starting_state_at_seed(rules, data, locations, start, 0)
}

/// Build an opening using the game seed.
///
/// # Errors
/// Returns a data error for invalid input or initialization failure.
pub fn starting_state_at_seed(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start: Date,
    seed: u64,
) -> Result<(EconomyState, Vec<String>), DataError> {
    starting_state_at_seed_with_fuel_climate(rules, data, locations, start, seed, &BTreeMap::new())
}

/// Build a completed opening using precomputed normal-year fuel climate.
/// To supply explicit first-day weather instead, call the deferred entry
/// [`starting_state_for_opening`] then [`super::finalize_opening_cold`].
///
/// # Errors
/// Returns a data error for invalid input or initialization failure.
pub fn starting_state_at_seed_with_fuel_climate(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start: Date,
    seed: u64,
    climate: &BTreeMap<String, StartFuelClimate>,
) -> Result<(EconomyState, Vec<String>), DataError> {
    let (mut state, report, _) =
        starting_state_for_opening(rules, data, locations, start, seed, climate)?;
    super::finalize_opening_cold(rules, &mut state, None)?;
    Ok((state, report))
}

/// Construct the structural world without authored stock, grants or finalizers, and without routes: no place is asked for
/// salt by another.
///
/// # Errors
/// Rejects invalid inputs or construction failures.
pub fn build_structural_state(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start: Date,
    seed: u64,
    climate: &BTreeMap<String, StartFuelClimate>,
) -> Result<(EconomyState, Vec<String>), DataError> {
    build_structural(rules, data, locations, start, seed, climate, None)
}

/// [`build_structural_state`] with the routes between the places. A place that boils salt is also asked for the salt of
/// the places in its reach, so where one boils the world is built twice, and the second is the start (CK-787).
///
/// # Errors
/// Rejects invalid inputs, construction failures or a network that cannot be searched.
pub fn build_structural_state_with_ways(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start: Date,
    seed: u64,
    climate: &BTreeMap<String, StartFuelClimate>,
    ways: &mut dyn Ways,
) -> Result<(EconomyState, Vec<String>), DataError> {
    build_structural(rules, data, locations, start, seed, climate, Some(ways))
}

/// Build the structural world and finish Stage A, leaving cold coverage and
/// fuel comfort for the caller to finalize after any imports.
///
/// # Errors
/// Rejects invalid construction, replay inputs or finalizer failures.
pub fn starting_state_for_opening(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start: Date,
    seed: u64,
    climate: &BTreeMap<String, StartFuelClimate>,
) -> Result<
    (
        EconomyState,
        Vec<String>,
        crate::opening_replay::StageAHandoff,
    ),
    DataError,
> {
    let (mut state, mut report) =
        build_structural_state(rules, data, locations, start, seed, climate)?;
    let before = super::opening_staffing_report(rules, &state)?;
    let people = super::OpeningPeople::unnamed(seed);
    let (handoff, _) = super::complete_stage_a(rules, data, locations, start, &people, &mut state)?;
    // The reports of the final hands take the place of the structural ones.
    report.retain(|line| !before.contains(line));
    report.extend(handoff.staffing.iter().cloned());
    report.extend(handoff.herds.iter().cloned());
    Ok((state, report, handoff))
}

fn build_structural(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start: Date,
    seed: u64,
    climate: &BTreeMap<String, StartFuelClimate>,
    ways: Option<&mut dyn Ways>,
) -> Result<(EconomyState, Vec<String>), DataError> {
    ck_sim::GameTime::from_date(start)
        .map_err(|error| missing_data("scenario start".into(), &error.to_string()))?;
    let first_payday = first_payday_for_start(start);
    let mut months = [0_u8; 12];
    for month in 1..=12_u8 {
        months[usize::from(month - 1)] = days_in_month(start.year, month)
            .map_err(|error| missing_data("scenario start".into(), &error.to_string()))?;
    }
    let year_days = months.iter().map(|days| u64::from(*days)).sum();
    months.rotate_left(usize::from(start.month - 1));
    let mut complete_climate = climate.clone();
    for location in locations {
        complete_climate
            .entry(location.id.clone())
            .or_insert_with(|| StartFuelClimate {
                months: [0; 12],
                month_days: months,
                month_now: 0,
                days_now: start.day - 1,
                year_days,
            });
    }
    let build = |asked: &BTreeMap<String, u128>| {
        starting_state_with_payday(
            rules,
            data,
            locations,
            start,
            first_payday,
            seed,
            &complete_climate,
            asked,
        )
    };
    let first = build(&BTreeMap::new())?;
    let asked = match ways {
        Some(ways) => salt_asks::asks(rules, &first.0, ways)?,
        None => BTreeMap::new(),
    };
    if asked.is_empty() {
        return Ok(first);
    }
    // Nothing of the first goes into the second but what is asked.
    drop(first);
    build(&asked)
}

pub(super) fn first_payday_for_start(start: Date) -> u8 {
    if start.day == 1 && start.hour <= 12 {
        start.month
    } else {
        start.month % 12 + 1
    }
}

pub(super) fn opening_fleece_for_payday(
    heads: u64,
    first_payday: u8,
    months: &[u8],
) -> Result<u64, DataError> {
    let settled_month = (first_payday + 10) % 12 + 1;
    herd::opening_fleece(heads, settled_month, months)
}
