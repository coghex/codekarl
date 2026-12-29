//! Yearly food, goods, and business forecasts.

use super::{
    BTreeMap, BigInt, BuildingState, BuildingType, DataError, ExactRatio, RecipeInput, Rules,
    credit_output, fraction_value, herd_maximums, herd_standard_level, missing_data,
    net_internal_outputs, settle_all_exact_with_nominal, zero,
};

#[cfg(test)]
use super::{settle_butchering, settle_goods, settle_shearing};

/// Annual food value from the building's milking levels at full staffing.
///
/// # Errors
/// Returns an error when saved building or rule dimensions are inconsistent.
pub fn projected_milk_food(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    month: u8,
) -> Result<u64, DataError> {
    projected_milk_food_with_added(rules, building, year, month).map(|(kcal, _)| kcal)
}

/// Annual milk food value together with cumulative forecast output added to `stock` per good.
pub(crate) fn projected_milk_food_with_added(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    month: u8,
) -> Result<(u64, Vec<u64>), DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("recipe.projection".into(), "unknown building"))?;
    if !building.level_records.iter().any(|record| {
        definition
            .methods
            .get(record.method as usize)
            .is_some_and(|method| {
                method
                    .recipes
                    .iter()
                    .any(|recipe| matches!(recipe.input, RecipeInput::Milk(_)))
            })
    }) {
        return Ok((0, vec![0; rules.goods.len()]));
    }
    if building.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "recipe.projection".into(),
            "stock dimensions do not match rules",
        ));
    }
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let mut added_stock = vec![0_u64; rules.goods.len()];
    let (_, milk) = yearly_recipe_projection_inner(
        rules,
        definition,
        building,
        year,
        month,
        &prices,
        None,
        Some(&mut added_stock),
    )?;
    let value = milk
        .iter()
        .zip(&rules.goods)
        .fold(zero(), |sum, (amount, good)| {
            sum + amount * BigInt::from(good.kcal)
        });
    let kcal = u64::try_from(value.to_integer())
        .map_err(|_| missing_data("recipe.projection".into(), "food overflow"))?;
    Ok((kcal, added_stock))
}

/// Project good-input recipes for a year, drawing each stored input only once.
#[cfg(test)]
pub(crate) fn yearly_goods_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
) -> Result<ExactRatio, DataError> {
    if !building.level_records.iter().any(|record| {
        definition
            .methods
            .get(record.method as usize)
            .is_some_and(|method| {
                method
                    .recipes
                    .iter()
                    .any(|recipe| matches!(recipe.input, RecipeInput::Good(_)))
            })
    }) {
        return Ok(zero());
    }
    let mut projected = building.clone();
    for record in &mut projected.level_records {
        record.paused = false;
    }
    projected.recipe_state.output_milli.clear();
    let pools = crate::building_job_pools(definition, &projected)?;
    let staffed = pools.iter().map(|pool| pool.places).collect::<Vec<_>>();
    let mut value = BigInt::from(0);
    for step in 0..12 {
        let days = ck_sim::days_in_month(year, month)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))?;
        let mut output = vec![0_u64; rules.goods.len()];
        let opened = settle_goods(
            rules,
            definition,
            &mut projected,
            &pools,
            &staffed,
            1,
            u64::from(days),
            1000,
            month,
            prices,
            &mut output,
        )?;
        for (index, made) in output.into_iter().enumerate() {
            value += BigInt::from(made) * BigInt::from(prices[index]);
            value -= BigInt::from(opened[index]) * BigInt::from(prices[index]);
            projected.stock[index] = projected.stock[index]
                .checked_add(made)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "stock overflow"))?;
        }
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    let mut result = ExactRatio::from_integer(value);
    for (index, good) in rules.goods.iter().enumerate() {
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        result += ExactRatio::new(
            BigInt::from(carry) * BigInt::from(prices[index]),
            1000.into(),
        );
    }
    Ok(result)
}

/// Project one year's butcherable surplus and expected herd increase.
#[cfg(test)]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn yearly_butcher_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
) -> Result<ExactRatio, DataError> {
    if !building.level_records.iter().any(|record| {
        definition
            .methods
            .get(record.method as usize)
            .is_some_and(|method| {
                method
                    .recipes
                    .iter()
                    .any(|recipe| matches!(recipe.input, RecipeInput::Butcher(_)))
            })
    }) {
        return Ok(zero());
    }
    let limits = herd_maximums(rules, building)?;
    let mut projected = building.clone();
    for record in &mut projected.level_records {
        record.paused = false;
    }
    let projected_limits = herd_maximums(rules, &projected)?;
    projected.recipe_state.output_milli.clear();
    projected.recipe_state.fleece.clear();
    let mut growth = vec![zero(); rules.herd_species.len()];
    let mut carry = growth.clone();
    for (index, species) in rules.herd_species.iter().enumerate() {
        let Some(limit) = limits[index] else { continue };
        let line = herd_standard_level(rules, limit);
        let current = *projected.herds.get(index).ok_or_else(|| {
            missing_data("recipe.forecast".into(), "herd dimensions do not match")
        })?;
        let projected_line = herd_standard_level(rules, projected_limits[index].unwrap_or(0));
        projected.herds[index] = projected_line
            .checked_add(current.saturating_sub(line))
            .ok_or_else(|| missing_data("recipe.forecast".into(), "herd overflow"))?;
        let Some(capacity) = definition.herds.get(&species.animal) else {
            continue;
        };
        let rate = species
            .births_pm_year
            .saturating_sub(species.deaths_pm_year);
        for record in &projected.level_records {
            let Some(method) = definition.methods.get(record.method as usize) else {
                continue;
            };
            if method.herding.as_deref() != Some(species.animal.as_str()) {
                continue;
            }
            let grazing = record
                .ground
                .as_ref()
                .and_then(|terrain| rules.grazing.get(terrain))
                .and_then(|values| values.get(&species.animal))
                .copied()
                .unwrap_or(0);
            growth[index] += ExactRatio::new(
                BigInt::from(capacity.maximum) * BigInt::from(grazing) * 7 * BigInt::from(rate),
                10_000_000.into(),
            );
        }
    }
    let pools = crate::building_job_pools(definition, &projected)?;
    let staffed = pools.iter().map(|pool| pool.places).collect::<Vec<_>>();
    let mut value = BigInt::from(0);
    for step in 0..12 {
        for (index, amount) in growth.iter().enumerate() {
            carry[index] += amount / BigInt::from(12);
            let whole = u64::try_from(carry[index].to_integer())
                .map_err(|_| missing_data("recipe.forecast".into(), "growth overflow"))?;
            carry[index] -= ExactRatio::from(whole);
            projected.herds[index] = projected.herds[index]
                .checked_add(whole)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "herd overflow"))?;
        }
        let days = ck_sim::days_in_month(year, month)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))?;
        let mut output = vec![0_u64; rules.goods.len()];
        let mut slaughter = vec![0_u64; rules.herd_species.len()];
        settle_butchering(
            rules,
            definition,
            &mut projected,
            &pools,
            &staffed,
            1,
            u64::from(days),
            1000,
            month,
            prices,
            &mut output,
            &mut slaughter,
        )?;
        for (index, made) in output.into_iter().enumerate() {
            value += BigInt::from(made) * BigInt::from(prices[index]);
        }
        for (index, count) in slaughter.into_iter().enumerate() {
            let animal = rules
                .goods
                .iter()
                .position(|good| good.id == rules.herd_species[index].animal)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "animal price missing"))?;
            value -= BigInt::from(count) * BigInt::from(prices[animal]);
        }
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    let mut result = ExactRatio::from_integer(value);
    for (index, good) in rules.goods.iter().enumerate() {
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        result += ExactRatio::new(
            BigInt::from(carry) * BigInt::from(prices[index]),
            1000.into(),
        );
    }
    Ok(result)
}

/// Project all recipe methods together for business value, holding the herd at today's heads.
#[cfg(test)]
pub(crate) fn yearly_recipe_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    year: u16,
    month: u8,
    prices: &[u64],
) -> Result<ExactRatio, DataError> {
    Ok(yearly_recipe_projection(rules, definition, building, year, month, prices)?.0)
}

pub(crate) struct BusinessUpkeep<'a> {
    pub reserved: &'a [u64],
    pub quality: &'a crate::FarmlandQuality,
    pub waters: &'a crate::PlaceWaters,
}

pub(crate) fn yearly_business_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    year: u16,
    month: u8,
    prices: &[u64],
    context: &BusinessUpkeep<'_>,
) -> Result<ExactRatio, DataError> {
    Ok(yearly_recipe_projection_inner(
        rules,
        definition,
        building,
        year,
        month,
        prices,
        Some(context),
        None,
    )?
    .0)
}

#[cfg(test)]
fn yearly_recipe_projection(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    year: u16,
    month: u8,
    prices: &[u64],
) -> Result<(ExactRatio, Vec<ExactRatio>), DataError> {
    yearly_recipe_projection_inner(rules, definition, building, year, month, prices, None, None)
}

#[expect(
    clippy::too_many_arguments,
    reason = "The yearly forecast tracks optional upkeep and cumulative stock bounds."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The yearly forecast follows the twelve monthly settlements in order."
)]
fn yearly_recipe_projection_inner(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
    upkeep: Option<&BusinessUpkeep<'_>>,
    mut added_stock: Option<&mut [u64]>,
) -> Result<(ExactRatio, Vec<ExactRatio>), DataError> {
    if upkeep.is_none()
        && !building.level_records.iter().any(|record| {
            definition
                .methods
                .get(record.method as usize)
                .is_some_and(|method| !method.recipes.is_empty())
        })
    {
        return Ok((zero(), vec![zero(); rules.goods.len()]));
    }
    let limits = herd_maximums(rules, building)?;
    let mut projected = building.clone();
    if let Some(context) = upkeep {
        crate::upkeep::protect_forecast_reserves(rules, &mut projected, context.reserved)?;
    }
    for record in &mut projected.level_records {
        record.paused = false;
    }
    projected.recipe_state.output_milli.clear();
    projected.recipe_state.output_fractions.clear();
    let rooms = crate::herd_rooms(rules, &projected)?;
    let pools = crate::building_job_pools(definition, &projected)?;
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let mut surplus = vec![0_u64; rules.herd_species.len()];
    let mut growth = vec![zero(); rules.herd_species.len()];
    let mut growth_carry = growth.clone();
    for (index, species) in rules.herd_species.iter().enumerate() {
        let Some(limit) = limits[index] else { continue };
        let heads = projected.herds.get(index).copied().unwrap_or(0);
        surplus[index] = heads.saturating_sub(herd_standard_level(rules, limit));
        let Some(capacity) = definition.herds.get(&species.animal) else {
            continue;
        };
        let rate = species
            .births_pm_year
            .saturating_sub(species.deaths_pm_year);
        for record in &projected.level_records {
            let Some(method) = definition.methods.get(record.method as usize) else {
                continue;
            };
            if method.herding.as_deref() != Some(species.animal.as_str()) {
                continue;
            }
            let grazing = record
                .ground
                .as_ref()
                .and_then(|terrain| rules.grazing.get(terrain))
                .and_then(|values| values.get(&species.animal))
                .copied()
                .unwrap_or(0);
            growth[index] += ExactRatio::new(
                BigInt::from(capacity.maximum) * BigInt::from(grazing) * 7 * BigInt::from(rate),
                10_000_000.into(),
            );
        }
    }
    let mut value = BigInt::from(0);
    let mut upkeep_adjustment = zero();
    let mut milk_made = vec![zero(); rules.goods.len()];
    for step in 0..12 {
        for (index, species) in rules.herd_species.iter().enumerate() {
            growth_carry[index] += &growth[index] / BigInt::from(12);
            let grown = u64::try_from(growth_carry[index].to_integer())
                .map_err(|_| missing_data("recipe.forecast".into(), "growth overflow"))?;
            growth_carry[index] -= ExactRatio::from(grown);
            surplus[index] = surplus[index]
                .checked_add(grown)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "surplus overflow"))?;
            if species.shearing_months.is_empty() {
                continue;
            }
            let Some(room) = rooms[index] else { continue };
            let heads = projected.herds.get(index).copied().unwrap_or(0);
            let standing = projected
                .level_records
                .iter()
                .filter(|record| {
                    definition
                        .methods
                        .get(record.method as usize)
                        .is_some_and(|method| {
                            method.herding.as_deref() == Some(species.animal.as_str())
                        })
                })
                .count() as u64;
            let grazing = if standing == 0 {
                0
            } else {
                projected.herd_grazing_sums.get(index).copied().unwrap_or(0) / standing
            };
            let prior = projected
                .recipe_state
                .fleece
                .get(&species.animal)
                .copied()
                .unwrap_or(0);
            let natural = crate::herd::ResultStep {
                heads,
                births: 0,
                deaths: 0,
                natural_deaths: 0,
                cap_deaths: 0,
                birth_carry: 0,
                death_carry: 0,
            };
            let fleece =
                crate::herd::grow_fleece(prior, heads, &natural, room, grazing, &ExactRatio::ONE)?;
            projected
                .recipe_state
                .fleece
                .insert(species.animal.clone(), fleece);
        }
        let days = ck_sim::days_in_month(year, month)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))?;
        let mut output = vec![0_u64; rules.goods.len()];
        let mut opened = vec![0_u64; rules.goods.len()];
        let mut slaughter = vec![0_u64; rules.herd_species.len()];
        let mut head_months = (0..rules.herd_species.len())
            .map(|index| {
                ExactRatio::from_integer(projected.herds.get(index).copied().unwrap_or(0).into())
            })
            .collect::<Vec<_>>();
        let mut nominal = vec![BTreeMap::new(); projected.level_records.len()];
        let mut internal_consumed = vec![zero(); rules.goods.len()];
        let slowed = if upkeep.is_some() {
            super::workshop_staffing(
                rules,
                definition,
                &projected,
                &pools,
                &staffed,
                &staffed,
                1000,
                (year, month),
                prices,
                &limits,
            )?
        } else {
            None
        };
        // A year's forecast assumes that the goods are sold, so it leaves the room in the store out: with it, a wright whose
        // store is full today would be valued at nothing and closed for a small wage debt (CK-657 A2).
        settle_all_exact_with_nominal(
            rules,
            definition,
            &mut projected,
            &pools,
            slowed.as_deref().unwrap_or(&staffed),
            1,
            u64::from(days),
            1000,
            month,
            prices,
            &mut output,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            &limits,
            None,
            Some(&mut surplus),
            Some(&mut milk_made),
            upkeep.map(|_| nominal.as_mut_slice()),
            Some(&mut internal_consumed),
        )?;
        if let Some(context) = upkeep {
            let year_days = if ck_sim::days_in_month(year, 2)
                .map_err(|error| missing_data("business.upkeep".into(), &error.to_string()))?
                == 29
            {
                366
            } else {
                365
            };
            let mut needs = crate::upkeep::schedule_levels_exact(
                definition,
                &mut projected,
                &pools,
                &staffed,
                crate::upkeep::Period {
                    day_scale: 1,
                    month_days: u64::from(days),
                    year_days,
                    closes_year: month == 12,
                },
            )?;
            needs.extend(crate::upkeep::container_needs(
                definition, &projected, &nominal,
            )?);
            let mut gross_by_level = Vec::with_capacity(projected.level_records.len());
            let mut raw_by_level = Vec::with_capacity(projected.level_records.len());
            for (index, record) in projected.level_records.iter().enumerate() {
                let method = definition
                    .methods
                    .get(record.method as usize)
                    .ok_or_else(|| missing_data("business.upkeep".into(), "unknown method"))?;
                let raw = crate::switching::normal_forecast_value(
                    rules,
                    definition,
                    prices,
                    method,
                    record.ground.as_deref(),
                    month,
                    context.quality,
                    context.waters,
                )?;
                let mut gross = raw.clone();
                for (id, amount) in &nominal[index] {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == *id)
                        .ok_or_else(|| missing_data("business.upkeep".into(), "unknown output"))?;
                    gross += amount * BigInt::from(prices[good]);
                }
                raw_by_level.push(raw);
                gross_by_level.push(gross);
            }
            let spare = projected.recipe_state.spare_fuel.as_ref();
            let fuel = crate::fuel::after_homes::held(rules, &projected, spare);
            let mut forecast = crate::upkeep::forecast_month_upkeep(
                rules,
                prices,
                &mut projected,
                &needs,
                &gross_by_level,
            )?;
            let spare = projected.recipe_state.spare_fuel.as_ref();
            let now = crate::fuel::after_homes::held(rules, &projected, spare);
            let spare = projected.recipe_state.spare_fuel.as_mut();
            crate::fuel::after_homes::spend_upkeep(spare, &fuel, &now);
            if slowed.is_some() {
                forecast.without_tools();
            }
            for (index, raw) in raw_by_level.iter().enumerate() {
                upkeep_adjustment -= raw * (ExactRatio::ONE - &forecast.factors[index]);
                upkeep_adjustment -= &forecast.costs[index];
            }
            for (id, milli) in crate::upkeep::reduce_outputs(&nominal, &forecast.factors)? {
                credit_output(rules, &mut projected, &mut output, &id, milli)?;
            }
        }
        net_internal_outputs(rules, &mut projected, &mut output, &internal_consumed)?;
        for (index, made) in output.into_iter().enumerate() {
            value += BigInt::from(made) * BigInt::from(prices[index]);
            value -= BigInt::from(opened[index]) * BigInt::from(prices[index]);
            projected.stock[index] = projected.stock[index]
                .checked_add(made)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "stock overflow"))?;
            if let Some(added) = added_stock.as_deref_mut() {
                added[index] = added[index].saturating_add(made);
            }
        }
        for (index, count) in slaughter.into_iter().enumerate() {
            let animal = rules
                .goods
                .iter()
                .position(|good| good.id == rules.herd_species[index].animal)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "animal price missing"))?;
            value -= BigInt::from(count) * BigInt::from(prices[animal]);
        }
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    let mut result = ExactRatio::from_integer(value) + upkeep_adjustment;
    // Work on spare fuel pays for what it burns, not for the units it opens (CK-809).
    let spare = projected.recipe_state.spare_fuel.as_ref();
    for (index, &price) in prices.iter().enumerate() {
        let (by_use, opened) = crate::fuel::after_homes::paid_by_use(spare, index);
        result += BigInt::from(opened) * BigInt::from(price);
        result -= ExactRatio::new(BigInt::from(by_use) * BigInt::from(price), 1000.into());
    }
    for (index, good) in rules.goods.iter().enumerate() {
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        result += ExactRatio::new(
            BigInt::from(carry) * BigInt::from(prices[index]),
            1000.into(),
        );
        result += fraction_value(projected.recipe_state.output_fractions.get(&good.id))?
            * BigInt::from(prices[index])
            / BigInt::from(1000);
    }
    Ok((result, milk_made))
}

/// Twelve months of wool at full staffing, holding the present headcounts fixed.
#[cfg(test)]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn yearly_shearing_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
) -> Result<ExactRatio, DataError> {
    if building.herds.is_empty()
        || !building.level_records.iter().any(|record| {
            definition
                .methods
                .get(record.method as usize)
                .is_some_and(|method| {
                    method
                        .recipes
                        .iter()
                        .any(|recipe| matches!(recipe.input, RecipeInput::Shear(_)))
                })
        })
    {
        return Ok(zero());
    }
    let mut projected = building.clone();
    for record in &mut projected.level_records {
        record.paused = false;
    }
    projected.recipe_state.output_milli.clear();
    let rooms = crate::herd_rooms(rules, &projected)?;
    let pools = crate::building_job_pools(definition, &projected)?;
    let staffed = pools.iter().map(|pool| pool.places).collect::<Vec<_>>();
    let mut output = vec![0_u64; rules.goods.len()];
    for step in 0..12 {
        for (index, species) in rules.herd_species.iter().enumerate() {
            if species.shearing_months.is_empty() {
                continue;
            }
            let Some(room) = rooms.get(index).copied().flatten() else {
                continue;
            };
            let heads = *projected.herds.get(index).ok_or_else(|| {
                missing_data("recipe.forecast".into(), "herd dimensions do not match")
            })?;
            let standing = projected
                .level_records
                .iter()
                .filter(|record| {
                    definition
                        .methods
                        .get(record.method as usize)
                        .is_some_and(|method| method.herding.as_deref() == Some(&species.animal))
                })
                .count() as u64;
            let grazing = if standing == 0 {
                0
            } else {
                projected.herd_grazing_sums.get(index).copied().unwrap_or(0) / standing
            };
            let prior = projected
                .recipe_state
                .fleece
                .get(&species.animal)
                .copied()
                .unwrap_or(0);
            let natural = crate::herd::ResultStep {
                heads,
                births: 0,
                deaths: 0,
                natural_deaths: 0,
                cap_deaths: 0,
                birth_carry: 0,
                death_carry: 0,
            };
            let fleece =
                crate::herd::grow_fleece(prior, heads, &natural, room, grazing, &ExactRatio::ONE)?;
            projected
                .recipe_state
                .fleece
                .insert(species.animal.clone(), fleece);
        }
        let days = ck_sim::days_in_month(year, month)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))?;
        settle_shearing(
            rules,
            definition,
            &mut projected,
            &pools,
            &staffed,
            1,
            u64::from(days),
            1000,
            month,
            prices,
            &mut output,
        )?;
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    let mut value = ExactRatio::ZERO;
    for (index, good) in rules.goods.iter().enumerate() {
        let whole = BigInt::from(output[index]) * 1000;
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        value += ExactRatio::new(
            (whole + BigInt::from(carry)) * BigInt::from(prices[index]),
            1000.into(),
        );
    }
    Ok(value)
}
