//! Herd capacity.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, Deserialize, JobPool, PlaceState, Rules,
    attributed_job_days_exact, building_job_pools, contracts, missing_data, status,
};

/// One good received for each slaughtered animal.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdYield {
    /// Good identifier.
    pub good: String,
    /// Whole units per head.
    pub units: u64,
}

/// A recurring herd product, with one of season or month.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdProduct {
    /// Good identifier.
    pub good: String,
    /// Thousandths of a unit per head per year.
    pub amount_milli: Option<u64>,
    /// Seasonal share table.
    pub season: Option<String>,
    /// Month of payment, when not seasonal.
    pub month: Option<u8>,
}

/// Rules for a species, in display and ledger order.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdSpecies {
    /// Species head supported by one herder.
    #[serde(default)]
    pub head_per_herder: u64,
    /// Butcher capacity consumed per slaughtered head.
    #[serde(default)]
    pub carcass_units: u64,
    /// Months in which this species' fleece may be shorn; empty for no fleece.
    #[serde(default)]
    pub shearing_months: Vec<u8>,
    /// Live animal good.
    pub animal: String,
    /// Births per thousand per year.
    pub births_pm_year: u64,
    /// Deaths per thousand per year.
    pub deaths_pm_year: u64,
    /// Emergency slaughter priority, lowest first.
    pub emergency_order: u32,
    /// Slaughter outputs in payout order.
    pub yields: Vec<HerdYield>,
    /// Recurring products in authored order.
    #[serde(default)]
    pub products: Vec<HerdProduct>,
    /// Dry bundles of manure that herders gather from one live head in a year (CK-739).
    #[serde(default)]
    pub manure_bundles_year: Option<u64>,
}

/// Capacity per farming level.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdCapacity {
    /// Maximum head per level.
    pub maximum: u64,
}

/// Herds do not supply goods automatically; recipes produce their products.
#[must_use]
pub fn herd_supplies(_rules: &Rules, _building: &BuildingType, _good_id: &str) -> bool {
    false
}

/// The herd species each good is the live animal of (CK-430), by good index: a species' animal is a good of the same id.
#[must_use]
pub fn live_species(rules: &Rules) -> Vec<Option<usize>> {
    rules
        .goods
        .iter()
        .map(|good| {
            rules
                .herd_species
                .iter()
                .position(|species| species.animal == good.id)
        })
        .collect()
}

/// A herd's standard level (r163): its maximum times the standard per-mille, rounded down.
///
/// # Panics
/// Panics if the standard share is above the whole.
#[must_use]
pub fn herd_standard_level(rules: &Rules, maximum: u64) -> u64 {
    u64::try_from(u128::from(maximum) * u128::from(rules.herd_standard_pm) / 1000)
        .expect("a share of a u64 fits a u64")
}

/// Standing herd room by species, including paused herding levels.
///
/// # Errors
/// Returns an error for invalid records or capacity overflow.
pub fn herd_rooms(rules: &Rules, building: &BuildingState) -> Result<Vec<Option<u64>>, DataError> {
    rooms_of_levels(rules, building, |_| true)
}

/// Herd room by species of the levels that are not paused.
pub(super) fn active_herd_rooms(
    rules: &Rules,
    building: &BuildingState,
) -> Result<Vec<Option<u64>>, DataError> {
    rooms_of_levels(rules, building, |record| !record.paused)
}

fn rooms_of_levels(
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

fn herding_soft_maximums(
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
