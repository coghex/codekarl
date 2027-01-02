//! Herd capacity.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, JobPool, PlaceState, Rules,
    attributed_job_days_exact, contracts, missing_data, status,
};
use crate::herd_rules::herd_standard_level;
use crate::ledger_ops::herds::herd_maximums;

/// The care that the herders present give the animals of one species, as an exact share of the work their levels ask for.
///
/// # Errors
/// Returns an error if levels, jobs or staffing do not fit together.
pub fn herding_care(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[u64],
    species: &str,
    day_scale: u64,
    manager_pm: u64,
) -> Result<ck_sim::exact_ratio::ExactRatio, DataError> {
    let staffed = staffed
        .iter()
        .map(|amount| ck_sim::exact_ratio::ExactRatio::from(*amount))
        .collect::<Vec<_>>();
    herding_care_exact(
        definition, building, pools, &staffed, species, day_scale, manager_pm,
    )
}

/// The care that the herds of a species get over `day_scale` days: the days worked by their herders, by the days that all places of their levels
/// hold, times the manager's part in thousandths. Where no level at work keeps the species it is the part that the building does unattended.
///
/// # Errors
/// Returns an error when a level names no method or producer, `day_scale` is zero, or a number overflows.
pub fn herding_care_exact(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ck_sim::exact_ratio::ExactRatio],
    species: &str,
    day_scale: u64,
    manager_pm: u64,
) -> Result<ck_sim::exact_ratio::ExactRatio, DataError> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    let mut days = ExactRatio::ZERO;
    let mut places = 0_u64;
    let mut attribution = BTreeMap::new();
    for (index, record) in building.level_records.iter().enumerate() {
        if record.paused {
            continue;
        }
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("herds.care".into(), "level names no method"))?;
        if method.herding.as_deref() != Some(species) {
            continue;
        }
        let producer = method
            .producer
            .as_deref()
            .ok_or_else(|| missing_data("herds.care".into(), "producer is missing"))?;
        let job = method
            .jobs
            .iter()
            .find(|job| job.id == producer)
            .ok_or_else(|| missing_data("herds.care".into(), "producer job is missing"))?;
        places = places
            .checked_add(u64::from(job.places))
            .ok_or_else(|| missing_data("herds.care".into(), "places overflow"))?;
        if let std::collections::btree_map::Entry::Vacant(entry) = attribution.entry(producer) {
            entry.insert(attributed_job_days_exact(
                definition, building, pools, staffed, producer,
            )?);
        }
        days += &attribution[producer][index];
    }
    if day_scale == 0 {
        return Err(missing_data("herds.care".into(), "day scale is zero"));
    }
    if places == 0 {
        return Ok(ExactRatio::from_signed(
            i128::from(definition.penalty_pm),
            1000,
        ));
    }
    Ok(days
        * ExactRatio::new(
            BigInt::from(manager_pm),
            BigInt::from(places) * BigInt::from(day_scale) * 1000,
        ))
}

/// The animals a building's herds offer above their standard levels and want below them, by species: `(offer, want)`, both zero where
/// the building keeps no such herd. This is the one place that reads the standard level.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn herd_levels(rules: &Rules, building: &BuildingState) -> Result<Vec<(u64, u64)>, DataError> {
    herd_maximums(rules, building)?
        .into_iter()
        .enumerate()
        .map(|(species, maximum)| {
            let Some(maximum) = maximum else {
                return Ok((0, 0));
            };
            let standard = herd_standard_level(rules, maximum);
            let count = building.herds.get(species).copied().unwrap_or(0);
            Ok((
                count.saturating_sub(standard),
                standard.saturating_sub(count),
            ))
        })
        .collect()
}

/// What each owner pop wants of each building's herds below standard (r163): a herd's shortfall split by the owners' positions as a
/// building's spare stock is, indexed `[building][pop][species]`.
pub(crate) fn herd_wants(
    rules: &Rules,
    place: &PlaceState,
) -> Result<Vec<Vec<Vec<u64>>>, DataError> {
    let species = rules.herd_species.len();
    let mut wants = vec![vec![vec![0_u64; species]; place.pops.len()]; place.buildings.len()];
    let mut owners_memo =
        super::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
    for (b, building) in place.buildings.iter().enumerate() {
        if building.herds.is_empty() || building.abandoned {
            continue;
        }
        if building.employment.len() != place.pops.len() {
            return Err(missing_data(
                format!("places.{}.buildings.{}.employment", place.id, building.kind),
                "employment dimensions do not match place pops",
            ));
        }
        let weights =
            super::ownership_shares::owner_shares_readonly_cached(place, b, &mut owners_memo)?;
        for (s, (_, shortfall)) in herd_levels(rules, building)?.into_iter().enumerate() {
            if shortfall == 0 {
                continue;
            }
            let shares = crate::ownership_shares::wide_shares(u128::from(shortfall), weights)
                .map_err(|problem| missing_data("market.herd_want".to_owned(), problem))?;
            for (pop, share) in shares.into_iter().enumerate() {
                wants[b][pop][s] = u64::try_from(share).map_err(|_| {
                    missing_data("market.herd_want".to_owned(), "share exceeds u64")
                })?;
            }
        }
    }
    Ok(wants)
}

/// The animals that each home wants for each building, with those it wants for its standing: by building, home and species.
///
/// # Errors
/// Returns an error for herds that do not fit the rules.
pub fn herd_wants_with_status(
    rules: &Rules,
    place: &PlaceState,
    locks: &contracts::PlaceEstateLocks,
) -> Result<Vec<Vec<Vec<u64>>>, DataError> {
    let mut wants = herd_wants(rules, place)?;
    let plan = status::herd_plan_with_locks(rules, place, locks, true)
        .ok_or_else(|| missing_data("market.herd_want".into(), "invalid status herd plan"))?;
    for (ordinary, increments) in wants.iter_mut().zip(plan.increments) {
        for (ordinary, increments) in ordinary.iter_mut().zip(increments) {
            for (ordinary, increment) in ordinary.iter_mut().zip(increments) {
                *ordinary = ordinary.checked_add(increment).ok_or_else(|| {
                    missing_data("market.herd_want".into(), "status increment overflow")
                })?;
            }
        }
    }
    Ok(wants)
}
