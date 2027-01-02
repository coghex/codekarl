//! Recruitment.

use super::{DataError, PlaceState, PopState, Rules, missing_data};
use crate::staffed_production::building_job_pools;

/// A nearby destination in deterministic nearest-first order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NearbyPlace {
    /// Destination place id.
    pub id: String,
    /// Approximate distance in ground metres.
    pub distance_m: u32,
}

pub(super) fn source_can_fill(
    source: &PopState,
    position_kind: &str,
    posted: u64,
    wage: u64,
) -> bool {
    if wage >= posted || source.workers == 0 {
        return false;
    }
    match position_kind {
        "labourer" => source.kind == "peasant",
        "clergy" => source.religion == "christianity" && source.kind != "clergy",
        _ => false,
    }
}

/// The pops of a place that have leave left and can fill an open position, the lowest wage first.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn source_order(
    rules: &Rules,
    place: &PlaceState,
    position_kind: &str,
    posted: u64,
    leave: &[u64],
) -> Result<Vec<usize>, DataError> {
    let mut sources = Vec::new();
    for (index, source) in place.pops.iter().enumerate() {
        if leave.get(index).copied().unwrap_or(0) == 0 {
            continue;
        }
        let wage = pop_wage_per_head(rules, place, index)?;
        if source_can_fill(source, position_kind, posted, wage) {
            sources.push((wage, index));
        }
    }
    sources.sort_by_key(|(wage, index)| (*wage, *index));
    Ok(sources.into_iter().map(|(_, index)| index).collect())
}

/// Accrue only the fractional part; unused whole departures expire this month.
///
/// # Errors
/// Returns an error for an invalid carry or rate, or if the leave does not fit a `u64`.
///
/// # Panics
/// Never: what is left is below 1000.
pub fn accrue_leave(
    workers: u64,
    away: u64,
    leave_pm: u16,
    carry: &mut u16,
) -> Result<u64, DataError> {
    if *carry >= 1000 || leave_pm > 1000 {
        return Err(missing_data(
            "employment.leave_pm".to_owned(),
            "invalid leave carry or rate",
        ));
    }
    let pool = u128::from(workers.saturating_sub(away)) * u128::from(leave_pm) + u128::from(*carry);
    let budget = u64::try_from(pool / 1000)
        .map_err(|_| missing_data("employment.leave_pm".to_owned(), "leave budget exceeds u64"))?;
    *carry = u16::try_from(pool % 1000).expect("remainder is below 1000");
    Ok(budget)
}

#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn recruitable(requested: u64, workers: u64, dependents: u64, removable: u64) -> u64 {
    if workers == 0 {
        return 0;
    }
    let mut low = 0_u64;
    let mut high = requested.min(workers);
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        let heads =
            u128::from(mid) + u128::from(mid) * u128::from(dependents) / u128::from(workers);
        if heads <= u128::from(removable) {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}

/// The mean posted wage of a worker of the home, over all its workers, those without a job included. A home without workers has none.
///
/// # Errors
/// Returns an error when a building or a job is not in the rules, or a total overflows.
pub(crate) fn pop_wage_per_head(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<u64, DataError> {
    let workers = place.pops[pop_index].workers;
    if workers == 0 {
        return Ok(0);
    }
    let mut total = 0_u128;
    for (building, employment) in place
        .buildings
        .iter()
        .zip(&place.pops[pop_index].employment)
    {
        let definition = rules
            .buildings
            .iter()
            .find(|kind| kind.id == building.kind)
            .ok_or_else(|| {
                missing_data("movement.wage".to_owned(), "building definition missing")
            })?;
        for pool in building_job_pools(definition, building)? {
            let rate = if definition.methods.is_empty() {
                u128::from(building.posted_wage()) * u128::from(pool.job.wage_weight_pm) / 1000
            } else {
                u128::from(building.wage_offers.get(&pool.job.id).copied().unwrap_or(0))
            };
            total = total
                .checked_add(
                    u128::from(employment.jobs.get(&pool.job.id).copied().unwrap_or(0)) * rate,
                )
                .ok_or_else(|| missing_data("movement.wage".to_owned(), "wage total overflow"))?;
        }
    }
    u64::try_from(total / u128::from(workers))
        .map_err(|_| missing_data("movement.wage".to_owned(), "wage per head exceeds u64"))
}
