//! Herd output, survivors and room changes when a method switches.

use super::{
    BuildingState, BuildingType, DataError, Fraction, HerdSwitch, LevelRecord, Method, Rules,
    amount, is_land, missing_data, switching_heads_for,
};

#[cfg(test)]
use super::{PlaceState, SignedFraction, building_job_pools, manager_factor, pool_staffing};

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
