//! Manure that herders gather from living herds, and its drying at the building (CK-739).

use crate::state_records::herds::BUNDLE;
#[cfg(test)]
use crate::state_records::herds::Drying;
use crate::{BuildingState, BuildingType, DataError, JobPool, Rules, missing_data};
use ck_sim::exact_ratio::ExactRatio;

/// The year's bundles, in thousandths, that a building's herds give at today's care: of each species the live animals that its active
/// herding levels have room for. `staffed` is today's work of each job pool, of which one worker's day is `day_scale`.
///
/// # Errors
/// Returns an error for invalid levels, pools or an overflowing amount.
pub fn yearly_milli(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    day_scale: u64,
    manager_pm: u64,
) -> Result<u64, DataError> {
    let overflow = || missing_data("manure.gathered".into(), "gathered manure overflow");
    if !may_gather(rules, building) {
        return Ok(0);
    }
    let rooms = crate::active_herd_rooms(rules, building)?;
    let mut total = 0_u64;
    for (index, species) in rules.herd_species.iter().enumerate() {
        let Some(rate) = species.manure_bundles_year else {
            continue;
        };
        let heads = building
            .herds
            .get(index)
            .copied()
            .unwrap_or(0)
            .min(rooms[index].unwrap_or(0));
        // The care of a herd without a post is the building's penalty factor, so it is asked only where there is one.
        if heads == 0 || !has_post(definition, building, &species.animal) {
            continue;
        }
        let care = crate::herding_care_exact(
            definition,
            building,
            pools,
            staffed,
            &species.animal,
            day_scale,
            manager_pm,
        )?;
        let care = (care * ExactRatio::from(1000_u64)).floor().to_integer();
        let care = u64::try_from(care).map_or(1000, |care| care.min(1000));
        total = heads
            .checked_mul(rate)
            .and_then(|bundles| bundles.checked_mul(care))
            .and_then(|milli| total.checked_add(milli))
            .ok_or_else(overflow)?;
    }
    Ok(total)
}

/// Whether a building can gather anything today: it stands with an owner and holds animals of a species with a rate.
#[must_use]
pub fn may_gather(rules: &Rules, building: &BuildingState) -> bool {
    !building.abandoned
        && rules
            .herd_species
            .iter()
            .zip(&building.herds)
            .any(|(species, &heads)| heads != 0 && species.manure_bundles_year.is_some())
}

/// One day's parts of a yearly amount in thousandths of a bundle.
///
/// # Errors
/// Returns an error for a year without days or an overflow.
pub fn day_parts(yearly_milli: u64, year_days: u64) -> Result<u64, DataError> {
    if !matches!(year_days, 365 | 366) {
        return Err(missing_data("manure.gathered".into(), "invalid year"));
    }
    yearly_milli
        .checked_mul(BUNDLE / 1000 / year_days)
        .ok_or_else(|| missing_data("manure.gathered".into(), "gathered manure overflow"))
}

fn has_post(definition: &BuildingType, building: &BuildingState, animal: &str) -> bool {
    building
        .level_records
        .iter()
        .filter(|record| !record.paused)
        .filter_map(|record| definition.methods.get(record.method as usize))
        .filter(|method| method.herding.as_deref() == Some(animal))
        .any(|method| {
            method
                .jobs
                .iter()
                .any(|job| Some(&job.id) == method.producer.as_ref() && job.places > 0)
        })
}

#[cfg(test)]
mod tests;
