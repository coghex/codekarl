//! Annual recipe and upkeep targets at full staffing.

use super::{
    BTreeMap, BigInt, DataError, ExactRatio, Input, Purpose, Rules, missing_data, repair_daily_use,
};

/// The days of each month in which `recipe` is worked: all of them in the months of its season.
fn worked_days(rules: &Rules, recipe: &crate::Recipe, year: u16) -> Result<[u64; 12], DataError> {
    let season = recipe
        .season
        .as_ref()
        .map(|season| {
            rules
                .seasons
                .get(season)
                .ok_or_else(|| missing_data("supply.targets".into(), "unknown season"))
        })
        .transpose()?;
    let mut days = [0; 12];
    for (month, days) in (1..=12).zip(&mut days) {
        let worked = season
            .is_none_or(|months| months.get(usize::from(month - 1)).copied().unwrap_or(0) > 0);
        if worked {
            *days = u64::from(
                ck_sim::days_in_month(year, month)
                    .map_err(|_| missing_data("supply.targets".into(), "invalid year"))?,
            );
        }
    }
    Ok(days)
}

/// The batches that `levels` levels make in `days` at full staffing with all their work on `recipe`.
fn batches_in(
    method: &crate::Method,
    recipe: &crate::Recipe,
    levels: u64,
    days: u64,
) -> Result<ExactRatio, DataError> {
    if recipe.work_milli == 0 {
        return Err(missing_data("supply.targets".into(), "zero work"));
    }
    // Nobody plans a year of work that is done to order (CK-877).
    if method.made_to_order.is_some() {
        return Ok(ExactRatio::ZERO);
    }
    let places = method
        .producer
        .as_ref()
        .and_then(|producer| method.jobs.iter().find(|job| job.id == *producer))
        .map_or(0, |job| u64::from(job.places));
    Ok(ExactRatio::new(
        BigInt::from(levels) * BigInt::from(places) * BigInt::from(days) * BigInt::from(1000),
        BigInt::from(recipe.work_milli),
    ))
}

/// The batches of `recipe` that `levels` levels of `method` make in a year at full staffing, with all their work on it: their
/// producers' days in the months of its season, over the work of one batch.
///
/// # Errors
/// Returns an error for a recipe without work, an unknown season or an invalid year.
pub fn yearly_batches(
    rules: &Rules,
    method: &crate::Method,
    recipe: &crate::Recipe,
    levels: u64,
    year: u16,
) -> Result<ExactRatio, DataError> {
    let days = worked_days(rules, recipe, year)?.iter().sum();
    batches_in(method, recipe, levels, days)
}

/// The same batches by the month in which they are made.
///
/// # Errors
/// As [`yearly_batches`].
pub(crate) fn monthly_batches(
    rules: &Rules,
    method: &crate::Method,
    recipe: &crate::Recipe,
    levels: u64,
    year: u16,
) -> Result<Vec<ExactRatio>, DataError> {
    worked_days(rules, recipe, year)?
        .into_iter()
        .map(|days| batches_in(method, recipe, levels, days))
        .collect()
}

/// The tools that a year of work wears out at full staffing, standing paused levels included: each level's own places at its own
/// factor, and the gear of its method. The upkeep of the walls is not in it.
///
/// # Errors
/// Returns an error for a level of an unknown method or an overflow.
pub(super) fn annual_work_tools(
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
) -> Result<ExactRatio, DataError> {
    let mut worked = 0_u128;
    let mut gear = 0_u128;
    for record in &building.level_records {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("supply.targets".into(), "unknown method"))?;
        let places = record
            .all_places(method)
            .ok_or_else(|| missing_data("supply.targets".into(), "workers overflow"))?;
        worked += u128::from(places)
            * u128::from(record.ore_factor_pm)
            * u128::from(method.worker_tools_milli);
        gear += u128::from(method.gear_annual_milli.get("tools").copied().unwrap_or(0));
    }
    Ok(ExactRatio::new(BigInt::from(worked), 1_000_000.into())
        + ExactRatio::new(BigInt::from(gear), 1000.into()))
}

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
    let zero = ExactRatio::ZERO;
    let mut result = Vec::new();
    let mut tools = annual_work_tools(definition, building)?;
    let mut containers = zero.clone();
    let mut cordage = zero.clone();
    for (method, count) in definition.methods.iter().zip(counts) {
        if count == 0 {
            continue;
        }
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
        if method.producer.is_none() {
            continue;
        }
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
            let batches = yearly_batches(rules, method, item, count, year)?;
            let makes = crate::recipe_batch::makes(rules, item)?;
            for requirement in crate::recipe_batch::requirements(rules, method, item)? {
                // Fuel and comfort-profile ingredients (soap's tallow) for a method on spare fuel keep their slot and ask for none (CK-809, CK-820).
                let target = if crate::rules_data::is_zero_procurement_input(
                    rules,
                    method,
                    &requirement.input,
                ) {
                    zero.clone()
                } else {
                    requirement.per_batch * &batches
                };
                result.push(Purpose {
                    input: requirement.input,
                    target,
                    daily_use: None,
                    backed: BTreeMap::new(),
                    makes: makes.clone(),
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
                        makes: Vec::new(),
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
                makes: Vec::new(),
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
                    makes: Vec::new(),
                }),
        );
    }
    Ok((result, upkeep))
}

/// Validates every non-`BuildingClass` input that `order_purposes` checks (prices, level records,
/// recipe outputs/seasons/work/requirements, and boat wear references) in the exact same order,
/// without allocating recipe/tool/boat `Purpose` vectors or performing `ExactRatio` batch math.
#[expect(
    clippy::too_many_lines,
    reason = "Mirrors order_purposes validation checks in exact error-precedence order."
)]
fn validate_order_purposes_inputs(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<(), DataError> {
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
    for record in &building.level_records {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("supply.targets".into(), "unknown method"))?;
        let _ = record
            .all_places(method)
            .ok_or_else(|| missing_data("supply.targets".into(), "workers overflow"))?;
    }
    for (method, count) in definition.methods.iter().zip(counts) {
        if count == 0 || method.producer.is_none() {
            continue;
        }
        let mut recipes = Vec::new();
        for item in &method.recipes {
            if !matches!(
                item.input,
                crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
            ) {
                continue;
            }
            let mut value = 0_u128;
            let mut overflowed = false;
            for (id, amount) in &item.outputs_milli {
                let index = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(|| missing_data("supply.targets".into(), "unknown output"))?;
                if !overflowed {
                    match u128::from(*amount)
                        .checked_mul(u128::from(prices[index]))
                        .and_then(|prod| value.checked_add(prod))
                    {
                        Some(next) => value = next,
                        None => overflowed = true,
                    }
                }
            }
            recipes.push((item, value, overflowed));
        }
        if recipes.len() > 1 {
            let any_overflow = recipes.iter().any(|(_, _, o)| *o);
            if any_overflow {
                let mut big: Vec<_> = recipes
                    .into_iter()
                    .map(|(item, _, _)| {
                        let mut v = BigInt::from(0);
                        for (id, amount) in &item.outputs_milli {
                            let idx = rules.goods.iter().position(|g| g.id == *id).unwrap_or(0);
                            v += BigInt::from(*amount) * BigInt::from(prices[idx]);
                        }
                        (item, v)
                    })
                    .collect();
                big.sort_by(|(a, av), (b, bv)| {
                    (bv * BigInt::from(a.work_milli)).cmp(&(av * BigInt::from(b.work_milli)))
                });
                for (item, _) in big {
                    let _ = worked_days(rules, item, year)?;
                    if item.work_milli == 0 {
                        return Err(missing_data("supply.targets".into(), "zero work"));
                    }
                    let _ = crate::recipe_batch::makes(rules, item)?;
                    let _ = crate::recipe_batch::requirements(rules, method, item)?;
                }
                continue;
            }
            recipes.sort_by(|(a, av, _), (b, bv, _)| {
                let lhs = bv.checked_mul(u128::from(a.work_milli));
                let rhs = av.checked_mul(u128::from(b.work_milli));
                match (lhs, rhs) {
                    (Some(l), Some(r)) => l.cmp(&r),
                    _ => (BigInt::from(*bv) * BigInt::from(a.work_milli))
                        .cmp(&(BigInt::from(*av) * BigInt::from(b.work_milli))),
                }
            });
        }
        for (item, _, _) in recipes {
            let _ = worked_days(rules, item, year)?;
            if item.work_milli == 0 {
                return Err(missing_data("supply.targets".into(), "zero work"));
            }
            let _ = crate::recipe_batch::makes(rules, item)?;
            let _ = crate::recipe_batch::requirements(rules, method, item)?;
        }
    }
    Ok(())
}

/// Validates boat wear references in the same order as `boat_purposes`.
fn validate_boat_purposes(rules: &Rules, building: &crate::BuildingState) -> Result<(), DataError> {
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
        let _ = crate::trade_data::good_index(rules, &kind.wear.good)?;
    }
    Ok(())
}

/// Computes only the `Input::BuildingClass(_)` structural upkeep and repair-intent purposes
/// needed by `repairs_first`, preserving exact `order_purposes` validation and error ordering
/// while skipping recipe, tool, herd, container, cordage, and boat target math.
pub(super) fn building_class_purposes_only(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    physical: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<Vec<Purpose>, DataError> {
    validate_order_purposes_inputs(rules, definition, building, year, prices)?;
    let zero = ExactRatio::ZERO;
    let mut targets = Vec::new();
    let units = crate::building_condition::standing_units(definition, building)
        .map_err(|problem| missing_data("supply.structural_upkeep".into(), problem))?;
    if units != 0 {
        let costs = rules.building_cost(&building.kind, building.form)?;
        let monthly = costs
            .monthly_upkeep(building.form.key(), units)
            .map_err(|problem| missing_data("supply.structural_upkeep".into(), problem))?;
        for (class, monthly_need) in monthly {
            if class == "tools" {
                continue;
            }
            let yearly = monthly_need * BigInt::from(12);
            if yearly > zero {
                targets.push(Purpose {
                    input: Input::BuildingClass(class.into()),
                    target: yearly,
                    daily_use: None,
                    backed: BTreeMap::new(),
                    makes: Vec::new(),
                });
            }
        }
    }
    if let Some(intent) = &building.condition.repair_intent {
        targets.extend(
            intent
                .remaining_materials
                .iter()
                .filter(|(_, amount)| amount.0 > zero)
                .map(|(class, amount)| Purpose {
                    input: Input::BuildingClass(class.clone()),
                    target: amount.0.clone(),
                    daily_use: repair_daily_use(&amount.0, &building.condition, intent),
                    backed: BTreeMap::new(),
                    makes: Vec::new(),
                }),
        );
    }
    validate_boat_purposes(rules, building)?;
    if let (Some(intent), Some(reserve)) = (
        physical.condition.repair_intent.as_ref(),
        physical
            .condition
            .repair_reserve
            .get(&crate::building_condition::RepairSource::Building),
    ) {
        for purpose in &mut targets {
            let Input::BuildingClass(class) = &purpose.input else {
                continue;
            };
            if purpose.daily_use.is_none() {
                continue;
            }
            let Some(original) = intent.remaining_materials.get(class) else {
                continue;
            };
            purpose.daily_use = repair_daily_use(&original.0, &physical.condition, intent);
            for (&index, lot) in reserve {
                let index = usize::try_from(index)
                    .map_err(|_| missing_data("supply.repair".into(), "good index overflow"))?;
                let item = rules
                    .goods
                    .get(index)
                    .ok_or_else(|| missing_data("supply.repair".into(), "unknown reserved good"))?;
                if crate::building_condition::building_class_supply(rules, item, class) != 0 {
                    purpose.backed.insert(
                        index,
                        ExactRatio::from_signed(i128::from(lot.reserved_milli), 1_000),
                    );
                }
            }
        }
    }
    Ok(targets)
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
            .entry(crate::trade_data::good_index(rules, &kind.wear.good)?)
            .or_default() += year;
    }
    Ok(wear
        .into_iter()
        .map(|(good, target)| Purpose {
            input: Input::Good(good),
            target,
            daily_use: None,
            backed: BTreeMap::new(),
            makes: Vec::new(),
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
