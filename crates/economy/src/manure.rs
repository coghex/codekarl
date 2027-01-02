//! Manure that herders gather from living herds, and its drying at the building (CK-739).

pub use crate::method_rules::MANURE;
use crate::state_records::herds::BUNDLE;
#[cfg(test)]
use crate::state_records::herds::DRYING_DAYS;
pub use crate::state_records::herds::Drying;
use crate::{BuildingState, BuildingType, DataError, JobPool, Rules, missing_data};
#[cfg(test)]
use ck_sim::Canonical;
use ck_sim::exact_ratio::ExactRatio;

/// The good's index, or none where the rules have no manure.
#[must_use]
pub fn good(rules: &Rules) -> Option<usize> {
    rules.goods.iter().position(|good| good.id == MANURE)
}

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

/// Check the good and the rates against each other: all of them or none, and no second source of the good.
///
/// # Errors
/// Names the entry at fault and what is wrong with it.
pub(crate) fn validate(rules: &Rules) -> Result<(), (String, String)> {
    let Some(good) = good(rules) else {
        return match rules
            .herd_species
            .iter()
            .find(|species| species.manure_bundles_year.is_some())
        {
            Some(species) => Err((rate_entry(&species.animal), format!("no good {MANURE}"))),
            None => Ok(()),
        };
    };
    if rules.goods[good].category_supplied("fuel", 1) == 0 {
        return Err((
            format!("goods.{MANURE}.supplies"),
            "must supply fuel".into(),
        ));
    }
    for species in &rules.herd_species {
        if species.manure_bundles_year.is_none_or(|rate| rate == 0) {
            return Err((
                rate_entry(&species.animal),
                "must be a positive whole number".into(),
            ));
        }
    }
    match other_source(rules, MANURE) {
        Some(entry) => Err((entry, format!("a second source of {MANURE}"))),
        None => Ok(()),
    }
}

/// The first herd or method that makes a good, by its entry in the data.
pub(crate) fn other_source(rules: &Rules, good: &str) -> Option<String> {
    let herd = rules.herd_species.iter().find(|species| {
        species.animal == good
            || species.yields.iter().any(|item| item.good == good)
            || species.products.iter().any(|item| item.good == good)
    });
    if let Some(species) = herd {
        return Some(format!("herd_species.{}", species.animal));
    }
    for building in &rules.buildings {
        for method in &building.methods {
            let made = method.annual_output.contains_key(good)
                || method.byproducts.contains_key(good)
                || method
                    .weight_byproducts
                    .iter()
                    .any(|item| item.good == good)
                || method.recipes.iter().any(|recipe| {
                    recipe.outputs_milli.contains_key(good)
                        || recipe
                            .physical_byproducts
                            .iter()
                            .any(|item| item.output_good == good)
                });
            if made {
                return Some(format!("buildings.{}.methods.{}", building.id, method.id));
            }
        }
    }
    None
}

fn rate_entry(animal: &str) -> String {
    format!("herd_species.{animal}.manure_bundles_year")
}

#[cfg(test)]
mod tests;
