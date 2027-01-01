//! Herd output, survivors and room changes when a method switches.

use super::{
    BuildingState, BuildingType, DataError, Fraction, HerdSwitch, LevelRecord, Method, PlaceState,
    Rules, amount, level_job_pools, missing_data,
};

#[cfg(test)]
use super::{SignedFraction, building_job_pools, manager_factor, pool_staffing};

#[expect(
    clippy::unnecessary_wraps,
    reason = "Forecast callers share a fallible interface"
)]
pub(super) fn herd_output(
    rules: &Rules,
    _place: &PlaceState,
    _building: &BuildingState,
    _def: &BuildingType,
    _heads: &[u64],
    _candidate_factor: Option<&Fraction>,
) -> Result<Vec<Fraction>, DataError> {
    Ok(vec![Fraction::integer(0); rules.goods.len()])
}

/// Project whole-head natural change over the next twelve paydays.
#[cfg(test)]
pub(super) fn natural_herd_value(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    month: u8,
    prices: &[u64],
) -> Result<SignedFraction, DataError> {
    let rooms = crate::herd_rooms(rules, building)?;
    let limits = crate::herd_maximums(rules, building)?;
    let pools = building_job_pools(def, building)?;
    let staffed = pool_staffing(
        &pools,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?;
    let manager = manager_factor(def, building, &vec![0; place.pops.len()], 1)?;
    let season = rules
        .seasons
        .get("herd_births")
        .ok_or_else(|| missing_data("seasons.herd_births".into(), "missing season"))?;
    let mut heads = building.herds.clone();
    let mut births = building.herd_birth_carries.clone();
    let mut deaths = building.herd_death_carries.clone();
    let mut gain = Fraction::integer(0);
    let mut loss = Fraction::integer(0);
    for offset in 0..12_u8 {
        let settled_month = (month - 1 + offset) % 12;
        for (index, species) in rules.herd_species.iter().enumerate() {
            let Some(room) = rooms[index] else { continue };
            let old = *heads
                .get(index)
                .ok_or_else(|| missing_data("look.herds".into(), "head dimensions do not match"))?;
            let standing = building
                .level_records
                .iter()
                .filter(|record| {
                    def.methods
                        .get(record.method as usize)
                        .is_some_and(|method| {
                            method.herding.as_deref() == Some(species.animal.as_str())
                        })
                })
                .count() as u64;
            let grazing = if standing == 0 {
                0
            } else {
                building.herd_grazing_sums[index] / standing
            };
            let care =
                crate::herding_care(def, building, &pools, &staffed, &species.animal, 1, manager)?;
            let result = crate::herd::step(&crate::herd::Step {
                heads: old,
                room,
                soft_limit: limits[index].unwrap_or(0),
                births_pm_year: species.births_pm_year,
                deaths_pm_year: species.deaths_pm_year,
                grazing_pm: grazing,
                birth_season_pm: u64::from(season[usize::from(settled_month)]),
                care: &care,
                condition_pm: crate::herd_condition::share_pm(
                    building.recipe_state.conditions.points(index),
                    crate::herd_condition::Give::Births,
                ),
                birth_carry: births[index],
                death_carry: deaths[index],
            })?;
            let good = rules
                .goods
                .iter()
                .position(|good| good.id == species.animal)
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            let price = *prices
                .get(good)
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            let points = building.recipe_state.conditions.points(index);
            let price = crate::herd_condition::worth(price, points);
            gain = gain.add(&Fraction::integer(
                u128::from(result.births) * u128::from(price),
            ));
            loss = loss.add(&Fraction::integer(
                u128::from(result.deaths) * u128::from(price),
            ));
            heads[index] = result.heads;
            births[index] = result.birth_carry;
            deaths[index] = result.death_carry;
        }
    }
    Ok(SignedFraction::difference(&gain, &loss))
}

pub(super) fn switching_heads(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    level: &LevelRecord,
    target: &Method,
) -> Result<HerdSwitch, DataError> {
    let mut levels = building.method_levels.clone();
    levels[level.method as usize] = levels[level.method as usize].saturating_sub(1);
    if let Some(index) = def.methods.iter().position(|method| method.id == target.id) {
        levels[index] = levels[index].saturating_add(1);
    }
    switching_heads_for(
        rules,
        building,
        def,
        &levels,
        is_land(target),
        target.herding.as_deref().map(|species| (species, 1)),
    )
}

pub(super) fn is_land(method: &Method) -> bool {
    ["usable_land", "forest", "bog"].contains(&method.resource.as_str())
}

pub(super) fn switching_heads_for(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    levels: &[u32],
    creates_land: bool,
    created_herding: Option<(&str, u64)>,
) -> Result<HerdSwitch, DataError> {
    if !building.herds.is_empty()
        || def
            .methods
            .iter()
            .any(|method| method.herding.is_some() || !method.recipes.is_empty())
    {
        let rooms = crate::herd_rooms(rules, building)?;
        let mut next = Vec::new();
        let mut gone = Vec::new();
        let mut founders = Vec::new();
        let mut dead = Vec::new();
        for (index, species) in rules.herd_species.iter().enumerate() {
            let current = building.herds.get(index).copied().unwrap_or(0);
            let room = rooms[index].unwrap_or(0);
            let lost = if room == 0 {
                0
            } else {
                current.saturating_sub(room.saturating_mul(2))
            };
            let created = if current == 0 {
                created_herding
                    .filter(|(name, _)| *name == species.animal)
                    .map_or(0, |(_, count)| count.saturating_mul(2))
            } else {
                0
            };
            let created = if room == 0 {
                created
            } else {
                created.min(room.saturating_mul(2))
            };
            next.push(current - lost + created);
            gone.push(0);
            founders.push(created);
            dead.push(lost);
        }
        return Ok((next, gone, founders, dead));
    }
    let keeping = def
        .methods
        .iter()
        .zip(levels)
        .filter(|(method, _)| is_land(method))
        .fold(0_u64, |sum, (_, levels)| {
            sum.saturating_add(u64::from(*levels))
        });
    let pools = level_job_pools(def, levels)?;
    let herder = pools.iter().find(|pool| pool.job.id == "herder");
    let has_butcher = pools.iter().any(|pool| pool.job.id == "butcher");
    let herders = herder.map_or(0, |pool| {
        building
            .employment
            .iter()
            .fold(0_u64, |sum, entry| {
                sum.saturating_add(entry.jobs.get("herder").copied().unwrap_or(0))
            })
            .min(pool.places)
    });
    let mut next = Vec::new();
    let mut gone = Vec::new();
    let mut founders = Vec::new();
    let mut dead = Vec::new();
    for (i, species) in rules.herd_species.iter().enumerate() {
        let current = building.herds.get(i).copied().unwrap_or(0);
        let land = keeping.saturating_mul(def.herds.get(&species.animal).map_or(0, |c| c.maximum));
        let soft = if herder.is_some() {
            land.min(herders.saturating_mul(species.head_per_herder))
        } else {
            land
        };
        let deaths = current.saturating_sub(land.saturating_mul(2));
        let survivors = current - deaths;
        let slaughter = if has_butcher {
            0
        } else {
            survivors.saturating_sub(soft)
        };
        let founder = if current == 0 && creates_land {
            keeping.saturating_mul(2).min(soft)
        } else {
            0
        };
        next.push(survivors - slaughter + founder);
        gone.push(slaughter);
        founders.push(founder);
        dead.push(deaths);
    }
    Ok((next, gone, founders, dead))
}

pub(super) fn herd_loss(
    rules: &Rules,
    conditions: &crate::herd_condition::Conditions,
    gone: &[u64],
    founders: &[u64],
    prices: &[u64],
) -> Result<Fraction, DataError> {
    let mut loss = Fraction::integer(0);
    for (i, species) in rules.herd_species.iter().enumerate() {
        let animal = rules
            .goods
            .iter()
            .position(|g| g.id == species.animal)
            .ok_or_else(|| missing_data(format!("goods.{}", species.animal), "missing"))?;
        let live = crate::herd_condition::worth(prices[animal], conditions.points(i));
        let live = Fraction::integer(u128::from(live));
        let mut yield_value = Fraction::integer(0);
        for item in &species.yields {
            let good = rules
                .goods
                .iter()
                .position(|g| g.id == item.good)
                .ok_or_else(|| missing_data(format!("goods.{}", item.good), "missing"))?;
            yield_value = yield_value.add(&amount(
                &[
                    u128::from(item.units),
                    u128::from(prices[good]),
                    u128::from(crate::herd_condition::carcass_pm(
                        rules,
                        &item.good,
                        conditions.points(i),
                    )),
                ],
                &[1000],
            ));
        }
        loss = loss.add(
            &live
                .saturating_sub(&yield_value)
                .mul(&Fraction::integer(u128::from(gone[i]))),
        );
        loss = loss.add(&live.mul(&Fraction::integer(u128::from(founders[i]))));
    }
    Ok(loss)
}
