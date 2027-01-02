//! The room for the animals of a building, and animals on their way in, out or to the butcher.

use crate::building_records::BuildingState;
use crate::construction_rules::BuildingType;
use crate::core_errors::DataError;
use crate::rules_data::{Rules, missing_data};
use crate::staffed_production::{JobPool, building_job_pools};
use crate::state_records::herds::{FULL, Group, HerdTransfer};
use std::collections::BTreeMap;

/// Standing herd room by species, including paused herding levels.
///
/// # Errors
/// Returns an error for invalid records or capacity overflow.
pub fn herd_rooms(rules: &Rules, building: &BuildingState) -> Result<Vec<Option<u64>>, DataError> {
    rooms_of_levels(rules, building, |_| true)
}

/// Herd room by species of the levels that are not paused.
///
/// # Errors
/// Returns an error for invalid records or capacity overflow.
pub fn active_herd_rooms(
    rules: &Rules,
    building: &BuildingState,
) -> Result<Vec<Option<u64>>, DataError> {
    rooms_of_levels(rules, building, |record| !record.paused)
}

pub(crate) fn rooms_of_levels(
    rules: &Rules,
    building: &BuildingState,
    counts: impl Fn(&crate::LevelRecord) -> bool,
) -> Result<Vec<Option<u64>>, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| {
            missing_data(
                format!("buildings.{}", building.kind),
                "definition is missing",
            )
        })?;
    rules
        .herd_species
        .iter()
        .map(|species| {
            let Some(capacity) = definition.herds.get(&species.animal) else {
                return Ok(None);
            };
            let mut room_milli = 0_u128;
            for record in building
                .level_records
                .iter()
                .filter(|record| counts(record))
            {
                let method = definition
                    .methods
                    .get(record.method as usize)
                    .ok_or_else(|| missing_data("herds.room".into(), "level names no method"))?;
                if method.herding.as_deref() != Some(species.animal.as_str()) {
                    continue;
                }
                let grazing = record
                    .ground
                    .as_ref()
                    .and_then(|ground| rules.grazing.get(ground))
                    .and_then(|values| values.get(&species.animal))
                    .copied()
                    .unwrap_or(0);
                room_milli = room_milli
                    .checked_add(u128::from(capacity.maximum) * u128::from(grazing))
                    .ok_or_else(|| missing_data("herds.room".into(), "room overflow"))?;
            }
            Ok(Some(u64::try_from(room_milli / 1000).map_err(|_| {
                missing_data("herds.room".into(), "room overflow")
            })?))
        })
        .collect()
}

pub(crate) fn herding_soft_maximums(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
) -> Result<Vec<Option<u64>>, DataError> {
    let pools = building_job_pools(definition, building)?;
    let staffed = pools
        .iter()
        .map(|pool| {
            building
                .employment
                .iter()
                .try_fold(0_u64, |sum, employment| {
                    sum.checked_add(employment.jobs.get(&pool.job.id).copied().unwrap_or(0))
                })
                .map(ck_sim::exact_ratio::ExactRatio::from)
                .ok_or_else(|| missing_data("herds.herders".into(), "workers overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    herding_soft_maximums_exact(rules, definition, building, &pools, &staffed)
}

/// The heads that the present herders can look after, by kind, where a method sets a number.
///
/// # Errors
/// Returns an error if the pools do not fit the building.
pub fn herding_soft_maximums_exact(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ck_sim::exact_ratio::ExactRatio],
) -> Result<Vec<Option<u64>>, DataError> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    if pools.len() != staffed.len() {
        return Err(missing_data(
            "herds.herders".into(),
            "pool dimensions do not match",
        ));
    }
    let rooms = herd_rooms(rules, building)?;
    let mut limits = Vec::with_capacity(rooms.len());
    for (species, room) in rules.herd_species.iter().zip(rooms) {
        let Some(room) = room else {
            limits.push(None);
            continue;
        };
        let mut supported = ExactRatio::ZERO;
        for (pool, filled) in pools.iter().zip(staffed) {
            if pool.places == 0 {
                continue;
            }
            let mut species_places = 0_u64;
            for record in building
                .level_records
                .iter()
                .filter(|record| !record.paused)
            {
                let method = definition
                    .methods
                    .get(record.method as usize)
                    .ok_or_else(|| missing_data("herds.level".into(), "level names no method"))?;
                if method.herding.as_deref() == Some(species.animal.as_str())
                    && method.producer.as_deref() == Some(pool.job.id.as_str())
                {
                    species_places = species_places
                        .checked_add(u64::from(
                            method
                                .jobs
                                .iter()
                                .find(|job| job.id == pool.job.id)
                                .map_or(0, |job| job.places),
                        ))
                        .ok_or_else(|| missing_data("herds.herders".into(), "places overflow"))?;
                }
            }
            supported += filled
                * ExactRatio::new(
                    BigInt::from(species_places) * BigInt::from(species.head_per_herder),
                    BigInt::from(pool.places),
                );
        }
        let whole = supported.to_integer();
        let limit = u64::try_from(whole)
            .map_err(|_| missing_data("herds.herders".into(), "capacity overflow"))?;
        limits.push(Some(room.min(limit)));
    }
    Ok(limits)
}

/// The soft maximum for each herd, or none where the building keeps no such species.
///
/// # Errors
/// Returns an error when the building definition or checked capacity is invalid.
pub fn herd_maximums(
    rules: &Rules,
    building: &BuildingState,
) -> Result<Vec<Option<u64>>, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| {
            missing_data(
                format!("buildings.{}", building.kind),
                "definition is missing",
            )
        })?;
    herding_soft_maximums(rules, definition, building)
}

/// The fat that the table counts apart from meat.
pub(crate) const TALLOW: &str = "tallow";

/// What a group in some condition gives, in thousandths of what it gives in full condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Give {
    /// Milk of the day.
    Milk,
    /// Births of the month.
    Births,
    /// Meat of a carcass.
    Meat,
    /// Tallow of a carcass.
    Tallow,
}

/// Milk, births, meat and tallow at 0, 250, 500, 750 and 1,000 points.
pub(crate) const TABLE: [[u64; 4]; 5] = [
    [0, 0, 250, 0],
    [0, 0, 500, 100],
    [500, 250, 750, 500],
    [1000, 1000, 1000, 1000],
    [1000, 1000, 1000, 1000],
];

/// The share, in thousandths, of `give` that animals in this condition keep, between the table's rows in a straight line.
#[inline]
#[must_use]
pub fn share_pm(points: u32, give: Give) -> u64 {
    let step = u64::from(FULL / 4);
    let points = u64::from(points.min(FULL));
    let row = usize::try_from(points / step).map_or(3, |row| row.min(3));
    let column = give as usize;
    let (low, high) = (TABLE[row][column], TABLE[row + 1][column]);
    low + (high - low) * (points - row as u64 * step) / step
}

/// The share, in thousandths, that a carcass keeps of one of its goods. Hide, skin, bone and wool do not shrink.
#[must_use]
pub fn carcass_pm(rules: &Rules, good: &str, points: u32) -> u64 {
    if good == TALLOW {
        return share_pm(points, Give::Tallow);
    }
    let food = rules
        .good_index_by_id(good)
        .is_some_and(|index| rules.goods[index].kcal > 0);
    if food {
        share_pm(points, Give::Meat)
    } else {
        1000
    }
}

/// What `heads` animals in this condition give of one good when each healthy one gives `units`, in whole units.
#[must_use]
pub fn carcass_units(
    rules: &Rules,
    good: &str,
    units: u64,
    heads: u64,
    points: u32,
) -> Option<u64> {
    let whole = heads.checked_mul(units)?;
    Some(share_of(whole, carcass_pm(rules, good, points)))
}

/// What these animals give when they are cut up at once, by good, in whole units: the yields of their kind in their condition, and the
/// wool that has grown on them, whatever their condition (CK-886).
///
/// # Errors
/// Returns an error for a good that the rules do not know and for an amount beyond the numbers.
pub fn carcasses(
    rules: &Rules,
    species: usize,
    animals: &HerdTransfer,
) -> Result<Vec<(usize, u64)>, DataError> {
    let overflow = || missing_data("herds.slaughter".into(), "yield overflow");
    let index = |good: &str| {
        rules
            .good_index_by_id(good)
            .ok_or_else(|| missing_data(format!("goods.{good}"), "missing good"))
    };
    let kind = rules.herd_species.get(species).ok_or_else(overflow)?;
    let mut given = Vec::new();
    for item in &kind.yields {
        let (heads, points) = (animals.heads, animals.condition());
        let units = carcass_units(rules, &item.good, item.units, heads, points);
        given.push((index(&item.good)?, units.ok_or_else(overflow)?));
    }
    let wool = (animals.fleece > 0)
        .then(|| shearing(rules, &kind.animal))
        .flatten();
    for (good, &milli) in wool.into_iter().flatten() {
        let units = u128::from(milli) * u128::from(animals.fleece) / (12_000 * 1000);
        given.push((index(good)?, u64::try_from(units).map_err(|_| overflow())?));
    }
    given.retain(|&(_, units)| units > 0);
    Ok(given)
}

/// What the shearers take from an animal with a full year's fleece.
pub(crate) fn shearing<'a>(rules: &'a Rules, animal: &str) -> Option<&'a BTreeMap<String, u64>> {
    let methods = rules.buildings.iter().flat_map(|kind| &kind.methods);
    let recipe = methods.flat_map(|method| &method.recipes).find(
        |recipe| matches!(&recipe.input, crate::RecipeInput::Shear(name) if name == animal),
    )?;
    Some(&recipe.outputs_milli)
}

/// So many thousandths of an amount, rounded down.
///
/// # Panics
/// Panics when the share does not fit, which takes more than a thousand thousandths.
#[inline]
#[must_use]
pub fn share_of(amount: u64, pm: u64) -> u64 {
    u64::try_from(u128::from(amount) * u128::from(pm) / 1000).expect("a share fits")
}

/// Animals that starved as they joined others on a movement count as lost at the place, and to the pop that received them if it lives
/// there. The day's own hunger and the payday's are in the production ledger instead.
///
/// # Errors
/// Returns an error when an amount is too large to count.
pub fn record_starved(
    rules: &Rules,
    place: &mut crate::PlaceState,
    pop: Option<usize>,
    species: usize,
    dead: u64,
) -> Result<(), DataError> {
    if dead == 0 {
        return Ok(());
    }
    let good = rules
        .good_index_by_id(&rules.herd_species[species].animal)
        .ok_or_else(|| missing_data("herds.starved".into(), "the animal is no good"))?;
    match pop {
        Some(pop) => crate::record_loss(rules, place, pop, good, dead),
        None => crate::record_place_loss(rules, place, good, dead),
    }
}

/// The animals of a species at the building.
///
/// # Errors
/// Returns an error when the building keeps no count of the species.
pub fn herd_of<'a>(
    building: &'a mut BuildingState,
    rules: &'a Rules,
    species: usize,
) -> Result<Group<'a>, DataError> {
    let heads = building
        .herds
        .get_mut(species)
        .ok_or_else(|| missing_data("herds".into(), "saved herd dimensions are missing"))?;
    Ok(Group {
        species,
        name: &rules.herd_species[species].animal,
        heads,
        fleece: &mut building.recipe_state.fleece,
        conditions: &mut building.recipe_state.conditions,
    })
}

/// Bring animals to the building.
///
/// # Errors
/// Returns an error when a count overflows.
pub fn put_heads(
    building: &mut BuildingState,
    rules: &Rules,
    species: usize,
    arriving: HerdTransfer,
) -> Result<u64, DataError> {
    herd_of(building, rules, species)?.put(arriving)
}

/// The animals of a species that the job holds.
pub fn herd_of_job<'a>(
    job: &'a mut crate::trade_data::Job,
    rules: &'a Rules,
    species: usize,
) -> Group<'a> {
    Group {
        species,
        name: &rules.herd_species[species].animal,
        heads: &mut job.animals[species],
        fleece: &mut job.fleece,
        conditions: &mut job.conditions,
    }
}

#[cfg(test)]
#[path = "herds_tests.rs"]
mod tests;
