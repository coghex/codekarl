//! Annual recipe and upkeep targets at full staffing.

use super::{
    BTreeMap, BigInt, DataError, ExactRatio, Input, Purpose, Rules, missing_data, repair_daily_use,
};

/// Full-staffing annual input targets, including standing paused levels.
///
/// Recipe inputs are in method and recipe rank order; tools, containers and
/// cordage follow in that order. Targets do not depend on current stock.
///
/// # Errors
/// Returns an error for invalid rules, level records, calendar or prices.
#[expect(
    clippy::too_many_lines,
    reason = "The annual purposes share one ordered walk over the level records."
)]
pub(super) fn annual_targets_parts(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<(Vec<Purpose>, Vec<Purpose>), DataError> {
    if prices.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.targets".into(),
            "price dimensions differ",
        ));
    }
    let mut counts = vec![0_u64; definition.methods.len()];
    for record in &building.level_records {
        let count = counts
            .get_mut(record.method as usize)
            .ok_or_else(|| missing_data("supply.targets".into(), "unknown method"))?;
        *count = count
            .checked_add(1)
            .ok_or_else(|| missing_data("supply.targets".into(), "level overflow"))?;
    }
    let year_days: u64 = (1..=12)
        .map(|month| ck_sim::days_in_month(year, month).map(u64::from))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| missing_data("supply.targets".into(), "invalid year"))?
        .into_iter()
        .sum();
    let zero = ExactRatio::ZERO;
    let mut result = Vec::new();
    let mut tools = zero.clone();
    let mut containers = zero.clone();
    let mut cordage = zero.clone();
    for (method_index, (method, count)) in definition.methods.iter().zip(counts).enumerate() {
        if count == 0 {
            continue;
        }
        // Each level's own places at its own factor.
        let worked: u64 = building
            .level_records
            .iter()
            .filter(|record| record.method as usize == method_index)
            .map(|record| {
                record
                    .all_places(method)?
                    .checked_mul(u64::from(record.ore_factor_pm))
            })
            .try_fold(0_u64, |sum, places| sum.checked_add(places?))
            .ok_or_else(|| missing_data("supply.targets".into(), "workers overflow"))?;
        tools += ExactRatio::new(BigInt::from(worked), 10_000.into());
        tools += ExactRatio::new(
            BigInt::from(count)
                * BigInt::from(method.gear_annual_milli.get("tools").copied().unwrap_or(0)),
            1000.into(),
        );
        cordage += ExactRatio::new(
            BigInt::from(count)
                * BigInt::from(
                    method
                        .gear_annual_milli
                        .get("cordage")
                        .copied()
                        .unwrap_or(0),
                ),
            1000.into(),
        );
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        let places = method
            .jobs
            .iter()
            .find(|job| job.id == producer)
            .map_or(0, |job| u64::from(job.places));
        let mut recipes = Vec::new();
        for item in &method.recipes {
            if !matches!(
                item.input,
                crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
            ) {
                continue;
            }
            let mut value = BigInt::from(0);
            for (id, amount) in &item.outputs_milli {
                let index = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(|| missing_data("supply.targets".into(), "unknown output"))?;
                value += BigInt::from(*amount) * BigInt::from(prices[index]);
            }
            recipes.push((item, value));
        }
        recipes.sort_by(|(a, av), (b, bv)| {
            (bv * BigInt::from(a.work_milli)).cmp(&(av * BigInt::from(b.work_milli)))
        });
        for (item, _) in recipes {
            if item.work_milli == 0 {
                return Err(missing_data("supply.targets".into(), "zero work"));
            }
            let days = if let Some(season) = &item.season {
                let months = rules
                    .seasons
                    .get(season)
                    .ok_or_else(|| missing_data("supply.targets".into(), "unknown season"))?;
                let mut days = 0_u64;
                for month in 1..=12 {
                    if months.get(usize::from(month - 1)).copied().unwrap_or(0) > 0 {
                        days +=
                            u64::from(ck_sim::days_in_month(year, month).map_err(|_| {
                                missing_data("supply.targets".into(), "invalid month")
                            })?);
                    }
                }
                days
            } else {
                year_days
            };
            let batches = ExactRatio::new(
                BigInt::from(count)
                    * BigInt::from(places)
                    * BigInt::from(days)
                    * BigInt::from(1000),
                BigInt::from(item.work_milli),
            );
            for requirement in crate::recipe_batch::requirements(rules, method, item)? {
                // Fuel and comfort-profile ingredients (soap's tallow) for a method on spare fuel keep their slot and ask for none (CK-809, CK-820).
                let target =
                    if crate::fuel::is_zero_procurement_input(rules, method, &requirement.input) {
                        zero.clone()
                    } else {
                        requirement.per_batch * &batches
                    };
                result.push(Purpose {
                    input: requirement.input,
                    target,
                    daily_use: None,
                    backed: BTreeMap::new(),
                });
            }
            for (good, output_milli) in &item.outputs_milli {
                if let Some(ratio) = method.containers_per_output.get(good) {
                    containers += &batches
                        * ExactRatio::new(
                            BigInt::from(*output_milli) * BigInt::from(ratio.numerator),
                            BigInt::from(1000) * BigInt::from(ratio.denominator),
                        );
                }
            }
        }
    }
    let mut upkeep = Vec::new();
    // Structural upkeep is a building purpose even when levels are paused.
    {
        let units = crate::building_condition::standing_units(definition, building)
            .map_err(|problem| missing_data("supply.structural_upkeep".into(), problem))?;
        if units != 0 {
            let costs = rules.building_cost(&building.kind, building.form)?;
            let monthly = costs
                .monthly_upkeep(building.form.key(), units)
                .map_err(|problem| missing_data("supply.structural_upkeep".into(), problem))?;
            for (class, monthly_need) in monthly {
                let yearly = monthly_need * BigInt::from(12);
                if class == "tools" {
                    tools += yearly;
                } else if yearly > zero {
                    upkeep.push(Purpose {
                        input: Input::BuildingClass(class.into()),
                        target: yearly,
                        daily_use: None,
                        backed: BTreeMap::new(),
                    });
                }
            }
        }
    }
    for (class, target) in [
        ("tools", tools),
        ("container", containers),
        ("cordage", cordage),
    ] {
        if target > zero {
            upkeep.push(Purpose {
                input: Input::Class {
                    id: class.into(),
                    quality: BTreeMap::new(),
                },
                target,
                daily_use: None,
                backed: BTreeMap::new(),
            });
        }
    }
    if let Some(intent) = &building.condition.repair_intent {
        upkeep.extend(
            intent
                .remaining_materials
                .iter()
                .filter(|(_, amount)| amount.0 > zero)
                .map(|(class, amount)| Purpose {
                    input: Input::BuildingClass(class.clone()),
                    target: amount.0.clone(),
                    daily_use: repair_daily_use(&amount.0, &building.condition, intent),
                    backed: BTreeMap::new(),
                }),
        );
    }
    Ok((result, upkeep))
}

/// The year's wear of the boats that the building's levels hold, at full staffing, paused levels included: one purpose for each
/// wear good. Only the planner in play adds them to the yearly targets: the year before the start wears no boat, so the replay
/// neither keeps stock for one nor draws any (CK-741).
///
/// # Errors
/// Returns an error for a boat of no kind or an unknown wear good.
pub(super) fn boat_purposes(
    rules: &Rules,
    building: &crate::BuildingState,
) -> Result<Vec<Purpose>, DataError> {
    let mut wear = BTreeMap::<usize, ExactRatio>::new();
    for record in &building.level_records {
        let Some((kind, way)) = record.boat.zip(record.boat_wear.way) else {
            continue;
        };
        if way.under_way == 0 {
            continue;
        }
        let kind = rules
            .vehicles
            .get(kind as usize)
            .ok_or_else(|| missing_data("supply.boats".into(), "unknown vehicle"))?;
        let year = ExactRatio::new(
            BigInt::from(kind.wear.units)
                * BigInt::from(rules.expedition.year_hours)
                * BigInt::from(way.under_way),
            BigInt::from(way.cycle) * BigInt::from(kind.wear_hours(rules)),
        );
        *wear
            .entry(crate::trade::good_index(rules, &kind.wear.good)?)
            .or_default() += year;
    }
    Ok(wear
        .into_iter()
        .map(|(good, target)| Purpose {
            input: Input::Good(good),
            target,
            daily_use: None,
            backed: BTreeMap::new(),
        })
        .collect())
}

/// Full-staffing annual recipe and upkeep targets in allocation order.
///
/// # Errors
/// Returns an error for invalid rules, records, calendar or prices.
pub fn annual_targets(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<Vec<Purpose>, DataError> {
    let (mut recipes, upkeep) = annual_targets_parts(rules, definition, building, year, prices)?;
    recipes.extend(upkeep);
    Ok(recipes)
}
