//! Opening level selection.

use super::{
    BTreeMap, BuildingType, Candidate, DataError, LandCounts, LevelRecord, MATURE_PAYDAYS, Rules,
    StartDemand, choose_terrain, derive_level_sums, land_claims, missing_data,
    opening_output_for_records, opening_recipes, seasonal_accounts, starting_method_output, upkeep,
    water_access,
};

pub(super) struct BuildingAssignment {
    pub(super) method_levels: Vec<u32>,
    pub(super) level_records: Vec<LevelRecord>,
    pub(super) method_suitability: Vec<Vec<u64>>,
    pub(super) herd_grazing_sums: Vec<u64>,
    pub(super) used_land: u32,
    pub(super) used_sea: u32,
    pub(super) used_units: u32,
    pub(super) output: BTreeMap<String, u64>,
    /// Why the building's levels were cut, when they were: no method had room (`Some(true)`), or a method had room and none
    /// served food or an unmet need (`Some(false)`).
    pub(super) cut_for_room: Option<bool>,
}

/// The methods of `building` that have room for one more level, each with what that level makes.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Candidates share the opening demand and terrain budget"
)]
pub(super) fn level_candidates(
    rules: &Rules,
    building: &BuildingType,
    land: &LandCounts,
    remaining_sea: u32,
    quality_pm: u16,
    assigned: &[u32],
    budget: Option<&land_claims::LandBudget>,
    units_left: u32,
    records: &[LevelRecord],
    culture: Option<&str>,
    calendar: (u16, u8),
    excluded_species: Option<&std::collections::BTreeSet<String>>,
) -> Result<Vec<Candidate>, DataError> {
    let mut candidates = Vec::new();
    for (index, method) in building.methods.iter().enumerate() {
        if !water_access(land, &method.id) {
            continue;
        }
        if method.herding.as_ref().is_some_and(|species| {
            excluded_species.is_some_and(|excluded| excluded.contains(species))
        }) {
            continue;
        }
        if method.size_units > units_left || (budget.is_none() && method.size_units != 5) {
            continue;
        }
        if budget.is_some() && !method.recipes.is_empty() {
            continue;
        }
        let terrain = if let (Some(species), Some(budget)) = (&method.herding, budget) {
            rules
                .terrain_order
                .iter()
                .enumerate()
                .filter_map(|(index, terrain)| {
                    if !method.herding_terrain.contains(terrain)
                        || !budget.terrains.get(terrain).is_some_and(|claim| {
                            claim.can_herd(u64::from(method.herding_land_size.unwrap_or(0)) * 1000)
                        })
                    {
                        return None;
                    }
                    let grazing = rules
                        .grazing
                        .get(terrain)
                        .and_then(|values| values.get(species))
                        .copied()
                        .unwrap_or(0);
                    (grazing > 0).then_some((grazing, std::cmp::Reverse(index), terrain.clone()))
                })
                .max()
                .map(|(_, _, terrain)| terrain)
        } else if method.resource == "none" {
            None
        } else if method.resource == "sea" {
            if remaining_sea == 0 {
                continue;
            }
            None
        } else if ["forest", "bog"].contains(&method.resource.as_str()) {
            let cells = land.land_cells.get(&method.resource).copied().unwrap_or(0);
            let needed = method.cells_per_level.unwrap_or(0);
            let fits = budget.map_or(needed > 0 && assigned[index] < cells / needed, |budget| {
                budget
                    .terrains
                    .get(&method.resource)
                    .is_some_and(|claim| claim.can_extract(u64::from(needed)))
            });
            if needed == 0 || !fits {
                continue;
            }
            Some(method.resource.clone())
        } else {
            let mut available = land.clone();
            if let Some(budget) = budget {
                for (terrain, fertility) in &mut available.fertility_pm {
                    if !budget.terrains.get(terrain).is_some_and(|claim| {
                        claim.can_crop(u64::from(building.land_per_level) * 1000)
                    }) {
                        *fertility = 0;
                    }
                }
            }
            let Some(terrain) = choose_terrain(
                rules,
                method,
                &available,
                u64::from(building.land_per_level) * 1000,
            ) else {
                continue;
            };
            Some(terrain)
        };
        if method.herding.is_some() && terrain.is_none() {
            continue;
        }
        let mut output = Vec::with_capacity(method.annual_output.len());
        for (good_id, base_output) in &method.annual_output {
            let good_index = rules
                .goods
                .iter()
                .position(|good| &good.id == good_id)
                .ok_or_else(|| {
                    missing_data(
                        format!("goods.{good_id}"),
                        "method output references unknown good",
                    )
                })?;
            let units = starting_method_output(
                rules,
                building,
                method,
                good_id,
                *base_output,
                terrain.as_deref(),
                quality_pm,
            )?;
            output.push((good_index, units));
        }
        let mut removed = Vec::new();
        let mut accompanies = Vec::new();
        if let (Some(species), Some(culture)) = (&method.herding, culture) {
            let before = opening_recipes::project(
                rules, building, records, culture, calendar.0, calendar.1,
            )?;
            let mut after_records = records.to_vec();
            after_records.push(LevelRecord {
                ore_claim: None,
                ore_factor_pm: 1000,
                paused: false,
                number: u32::try_from(after_records.len())
                    .map_err(|_| missing_data("projection".into(), "level overflow"))?,
                method: u32::try_from(index)
                    .map_err(|_| missing_data("projection".into(), "method overflow"))?,
                ground: terrain.clone(),
                paydays: MATURE_PAYDAYS,
                unpaid_work: BTreeMap::new(),
                upkeep_year: BTreeMap::new(),
                unpaid_month: BTreeMap::new(),
                shear_month: upkeep::ShearMonth::default(),
                last_switch: None,
                byproduct_carries: BTreeMap::new(),
                paydays_at_pause: None,
                paused_month: None,
            });
            let mut room = units_left - method.size_units;
            for (id, needed) in [
                ("butchering", rules.peoples.eats(culture, species)),
                ("milking", rules.peoples.milks(culture, species)),
            ] {
                if !needed {
                    continue;
                }
                if let Some(processor) = building
                    .methods
                    .iter()
                    .position(|candidate| candidate.id == id)
                    && assigned[processor] == 0
                    && building.methods[processor].size_units <= room
                {
                    room -= building.methods[processor].size_units;
                    accompanies.push(processor);
                    after_records.push(LevelRecord {
                        ore_claim: None,
                        ore_factor_pm: 1000,
                        paused: false,
                        number: u32::try_from(after_records.len())
                            .map_err(|_| missing_data("projection".into(), "level overflow"))?,
                        method: u32::try_from(processor)
                            .map_err(|_| missing_data("projection".into(), "method overflow"))?,
                        ground: None,
                        paydays: MATURE_PAYDAYS,
                        unpaid_work: BTreeMap::new(),
                        upkeep_year: BTreeMap::new(),
                        unpaid_month: BTreeMap::new(),
                        shear_month: upkeep::ShearMonth::default(),
                        last_switch: None,
                        byproduct_carries: BTreeMap::new(),
                        paydays_at_pause: None,
                        paused_month: None,
                    });
                }
            }
            let after = opening_recipes::project(
                rules,
                building,
                &after_records,
                culture,
                calendar.0,
                calendar.1,
            )?;
            for (good, (old, new)) in before.into_iter().zip(after).enumerate() {
                if new >= old {
                    let amount = u128::try_from((new - old).to_integer())
                        .map_err(|_| missing_data("projection".into(), "output overflow"))?;
                    if amount != 0 {
                        output.push((good, amount));
                    }
                } else {
                    let amount = u128::try_from((old - new).to_integer())
                        .map_err(|_| missing_data("projection".into(), "output overflow"))?;
                    if amount != 0 {
                        removed.push((good, amount));
                    }
                }
            }
        }
        if ["monastery", "nunnery"].contains(&building.id.as_str()) {
            let companion = match method.id.as_str() {
                "monastic_farming" | "nunnery_farming" => Some("brewing"),
                "beekeeping" => Some("mead_making"),
                _ => None,
            };
            if let Some(companion) = companion {
                let mut after = records.to_vec();
                after.push(LevelRecord {
                    ore_claim: None,
                    ore_factor_pm: 1000,
                    paused: false,
                    number: u32::try_from(after.len())
                        .map_err(|_| missing_data("projection.drinks".into(), "level overflow"))?,
                    method: u32::try_from(index)
                        .map_err(|_| missing_data("projection.drinks".into(), "method overflow"))?,
                    ground: terrain.clone(),
                    paydays: MATURE_PAYDAYS,
                    unpaid_work: BTreeMap::new(),
                    upkeep_year: BTreeMap::new(),
                    unpaid_month: BTreeMap::new(),
                    shear_month: upkeep::ShearMonth::default(),
                    last_switch: None,
                    byproduct_carries: BTreeMap::new(),
                    paydays_at_pause: None,
                    paused_month: None,
                });
                if let Some(companion_index) = building
                    .methods
                    .iter()
                    .position(|item| item.id == companion)
                    && assigned[companion_index] == 0
                    && building.methods[companion_index].size_units
                        <= units_left - method.size_units
                {
                    accompanies.push(companion_index);
                    after.push(LevelRecord {
                        ore_claim: None,
                        ore_factor_pm: 1000,
                        paused: false,
                        number: u32::try_from(after.len()).map_err(|_| {
                            missing_data("projection.drinks".into(), "level overflow")
                        })?,
                        method: u32::try_from(companion_index).map_err(|_| {
                            missing_data("projection.drinks".into(), "method overflow")
                        })?,
                        ground: None,
                        paydays: MATURE_PAYDAYS,
                        unpaid_work: BTreeMap::new(),
                        upkeep_year: BTreeMap::new(),
                        unpaid_month: BTreeMap::new(),
                        shear_month: upkeep::ShearMonth::default(),
                        last_switch: None,
                        byproduct_carries: BTreeMap::new(),
                        paydays_at_pause: None,
                        paused_month: None,
                    });
                }
                // Neither drink source changes a herd, so its recipe projection cancels in the delta.
                let before_supply = opening_output_for_records(
                    rules, building, records, None, calendar, quality_pm,
                )?;
                let after_supply = opening_output_for_records(
                    rules, building, &after, None, calendar, quality_pm,
                )?;
                output.clear();
                removed.clear();
                for (good, definition) in rules.goods.iter().enumerate() {
                    let before = before_supply.get(&definition.id).copied().unwrap_or(0);
                    let after = after_supply.get(&definition.id).copied().unwrap_or(0);
                    if after > before {
                        output.push((good, u128::from(after - before)));
                    }
                    if before > after {
                        removed.push((good, u128::from(before - after)));
                    }
                }
            }
        }
        candidates.push(Candidate {
            index,
            terrain,
            output,
            removed,
            accompanies,
        });
    }
    Ok(candidates)
}

/// Give each of a building's `wanted` levels a method, one at a time, by the place's needs and then
/// its empty orders (economy design §3.4); `demand` carries from building to building.
#[cfg(test)]
pub(super) fn assign_building_levels(
    rules: &Rules,
    building: &BuildingType,
    wanted: u32,
    land: &mut LandCounts,
    remaining_sea: &mut u32,
    demand: &mut StartDemand,
    quality_pm: u16,
) -> Result<BuildingAssignment, DataError> {
    let capacity_units = wanted
        .checked_mul(5)
        .ok_or_else(|| missing_data("projection".into(), "capacity overflow"))?;
    assign_building_levels_with_budget(
        rules,
        building,
        capacity_units,
        land,
        remaining_sea,
        demand,
        quality_pm,
        None,
        None,
        (1, 1),
        None,
        None,
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The opening allocator preserves its shared budgets and placement order"
)]
pub(super) fn assign_building_levels_with_budget(
    rules: &Rules,
    building: &BuildingType,
    unit_capacity: u32,
    land: &mut LandCounts,
    remaining_sea: &mut u32,
    demand: &mut StartDemand,
    quality_pm: u16,
    mut budget: Option<&mut land_claims::LandBudget>,
    culture: Option<&str>,
    calendar: (u16, u8),
    reserved_horse: Option<usize>,
    excluded_species: Option<&std::collections::BTreeSet<String>>,
) -> Result<BuildingAssignment, DataError> {
    let mut assigned = vec![0_u32; building.methods.len()];
    let mut level_records = Vec::<LevelRecord>::new();
    let mut used_land = 0_u32;
    let mut used_sea = 0_u32;
    let mut output = BTreeMap::<String, u64>::new();
    let mut cut_for_room = None;
    let mut used_units = 0_u32;
    if let Some(index) = reserved_horse {
        let method = &building.methods[index];
        if method.size_units > unit_capacity {
            return Err(missing_data(
                "projection.horses".into(),
                "horse level exceeds capacity",
            ));
        }
        let cost = u64::from(method.herding_land_size.unwrap_or(0)) * 1000;
        budget
            .as_deref_mut()
            .ok_or_else(|| missing_data("projection.horses".into(), "missing land budget"))?
            .claim_herd("pasture", cost)?;
        let fertility = land
            .fertility_pm
            .get_mut("pasture")
            .ok_or_else(|| missing_data("projection.horses".into(), "missing pasture"))?;
        *fertility = fertility
            .checked_sub(cost)
            .ok_or_else(|| missing_data("projection.horses".into(), "pasture exhausted"))?;
        used_units = method.size_units;
        assigned[index] = 1;
        used_land = u32::try_from(cost / 1000).unwrap_or(u32::MAX);
        level_records.push(LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            paused: false,
            number: 0,
            method: u32::try_from(index)
                .map_err(|_| missing_data("projection".into(), "method overflow"))?,
            ground: Some("pasture".into()),
            paydays: MATURE_PAYDAYS,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        });
    }
    while used_units < unit_capacity {
        let candidates = level_candidates(
            rules,
            building,
            land,
            *remaining_sea,
            quality_pm,
            &assigned,
            budget.as_deref(),
            unit_capacity - used_units,
            &level_records,
            culture,
            calendar,
            excluded_species,
        )?;
        let shares = if budget.is_some() {
            assigned
                .iter()
                .zip(&building.methods)
                .map(|(count, method)| count.saturating_mul(method.size_units))
                .collect::<Vec<_>>()
        } else {
            assigned.clone()
        };
        let mut chosen = demand.choose(rules, building, &candidates, &shares);
        let mut raised = None;
        if chosen.is_none() {
            raised = Some(demand.raise());
            chosen = demand.choose(rules, building, &candidates, &shares);
            if chosen.is_none() {
                chosen = StartDemand::fallback(rules, building, &candidates);
            }
        }
        let Some(position) = chosen else {
            if let Some(before) = raised {
                demand.undo(before);
            }
            cut_for_room = Some(candidates.is_empty());
            break;
        };
        let Candidate {
            index,
            terrain,
            output: level_output,
            removed,
            accompanies,
        } = candidates
            .into_iter()
            .nth(position)
            .expect("the chosen candidate exists");
        let method = &building.methods[index];
        used_units = used_units
            .checked_add(method.size_units)
            .ok_or_else(|| missing_data("projection".into(), "capacity overflow"))?;
        assigned[index] += 1;
        level_records.push(LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            paused: false,
            number: u32::try_from(level_records.len())
                .map_err(|_| missing_data("projection".to_owned(), "level count overflow"))?,
            method: u32::try_from(index)
                .map_err(|_| missing_data("projection".to_owned(), "method count overflow"))?,
            ground: terrain.clone(),
            paydays: MATURE_PAYDAYS,
            unpaid_work: seasonal_accounts(rules, building, method),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        });
        demand.withdraw(rules, &removed);
        demand.provide(rules, &level_output);
        for (good, units) in removed {
            let amount = u64::try_from(units)
                .map_err(|_| missing_data("projection".into(), "output overflow"))?;
            let existing = output.entry(rules.goods[good].id.clone()).or_default();
            *existing = existing.saturating_sub(amount);
        }
        for processor in accompanies {
            let processor_method = &building.methods[processor];
            used_units = used_units
                .checked_add(processor_method.size_units)
                .ok_or_else(|| missing_data("projection".into(), "capacity overflow"))?;
            assigned[processor] += 1;
            level_records.push(LevelRecord {
                ore_claim: None,
                ore_factor_pm: 1000,
                paused: false,
                number: u32::try_from(level_records.len())
                    .map_err(|_| missing_data("projection".into(), "level overflow"))?,
                method: u32::try_from(processor)
                    .map_err(|_| missing_data("projection".into(), "method overflow"))?,
                ground: None,
                paydays: MATURE_PAYDAYS,
                unpaid_work: BTreeMap::new(),
                upkeep_year: BTreeMap::new(),
                unpaid_month: BTreeMap::new(),
                shear_month: upkeep::ShearMonth::default(),
                last_switch: None,
                byproduct_carries: BTreeMap::new(),
                paydays_at_pause: None,
                paused_month: None,
            });
        }
        if let Some(budget) = budget.as_deref_mut() {
            if method.herding.is_some() {
                budget.claim_herd(
                    terrain.as_deref().expect("herding has terrain"),
                    u64::from(method.herding_land_size.unwrap_or(0)) * 1000,
                )?;
            } else if method.resource == "usable_land" {
                budget.claim_crop(
                    terrain.as_deref().expect("crop has terrain"),
                    u64::from(building.land_per_level) * 1000,
                )?;
            } else if ["forest", "bog"].contains(&method.resource.as_str()) {
                budget.claim_extraction(
                    &method.resource,
                    u64::from(method.cells_per_level.unwrap_or(0)),
                )?;
            }
        }
        if method.resource == "sea" {
            used_sea = used_sea.saturating_add(1);
        } else if method.resource == "usable_land" || method.herding.is_some() {
            let terrain = terrain.as_ref().expect("land method has terrain");
            let fertility = land
                .fertility_pm
                .get_mut(terrain)
                .expect("selected terrain exists");
            let cost = if method.herding.is_some() {
                u64::from(method.herding_land_size.unwrap_or(0)) * 1000
            } else {
                u64::from(building.land_per_level) * 1000
            };
            *fertility -= cost;
            used_land = used_land.saturating_add(u32::try_from(cost / 1000).unwrap_or(u32::MAX));
        }
        for (good_index, units) in level_output {
            let produced = u64::try_from(units)
                .map_err(|_| missing_data("projection".to_owned(), "annual output exceeds u64"))?;
            let current = output
                .entry(rules.goods[good_index].id.clone())
                .or_default();
            *current = (*current).checked_add(produced).ok_or_else(|| {
                missing_data("projection".to_owned(), "annual output sum overflow")
            })?;
        }
    }
    let (method_suitability, herd_grazing_sums) =
        derive_level_sums(rules, building, &level_records)?;
    Ok(BuildingAssignment {
        method_levels: assigned,
        level_records,
        method_suitability,
        herd_grazing_sums,
        used_land,
        used_sea,
        used_units,
        output,
        cut_for_room,
    })
}
