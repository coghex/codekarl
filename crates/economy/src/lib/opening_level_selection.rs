//! Opening level selection.

use std::collections::BTreeSet;

use super::{
    BTreeMap, BuildingType, Candidate, DataError, FOOD_NEED, FreeGround, LandCounts, LevelOutput,
    LevelRecord, MATURE_PAYDAYS, Method, Rules, StartDemand, bigint, carried, choose_terrain,
    derive_level_sums, land_claims, missing_data, opening_output_for_records,
    opening_output_of_herds, opening_recipes, own_level, place_opening_shearing, seasonal_accounts,
    starting_method_output, trade_food_for_opening_shearing, upkeep, water_access,
};

#[path = "opening_level_selection/dairy_herds.rs"]
mod dairy_herds;
#[path = "opening_level_selection/months_food.rs"]
mod months_food;
#[path = "opening_level_selection/salt_pans.rs"]
mod salt_pans;
pub(super) use dairy_herds::{PlaceNeed, with_dairy_herds};
pub(super) use salt_pans::{burns_only_fuel, cheapest_pan, has_salt_pans};

#[derive(Clone)]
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
    /// The people of each job that a camp may call from other work, where levels were added to it by need (CK-740).
    pub(super) fuel_hands: BTreeMap<String, u64>,
}

/// The building whose levels are placed, and what its output is worked with.
pub(super) struct Site<'a> {
    pub(super) rules: &'a Rules,
    pub(super) building: &'a BuildingType,
    pub(super) quality_pm: &'a crate::FarmlandQuality,
    pub(super) culture: Option<&'a str>,
    pub(super) calendar: (u16, u8),
}

/// The land and sea a place's buildings share.
pub(super) struct Ground<'a> {
    pub(super) land: &'a mut LandCounts,
    pub(super) sea: u32,
    pub(super) budget: Option<&'a mut land_claims::LandBudget>,
    /// The forest and bog beyond the place's land; without it nothing is cut there.
    pub(super) free: Option<FreeGround>,
}

/// A copy of a place's land budget, for a trial.
fn budget_copy(ground: &Ground) -> Option<land_claims::LandBudget> {
    ground
        .budget
        .as_deref()
        .map(|budget| land_claims::LandBudget {
            terrains: budget.terrains.clone(),
        })
}

/// A herding level to place again as it stands: its method, its ground and the processors placed with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HerdLevel {
    pub(super) method: usize,
    pub(super) ground: Option<String>,
    pub(super) companions: Vec<usize>,
}

/// A building's levels while they are being placed.
#[derive(Clone)]
pub(super) struct Placing {
    assigned: Vec<u32>,
    level_records: Vec<LevelRecord>,
    used_land: u32,
    used_sea: u32,
    used_units: u32,
    output: BTreeMap<String, u64>,
    cut_for_room: Option<bool>,
}

/// A mature level of `method` as the opening records it.
pub(super) fn opening_level(
    number: usize,
    method: usize,
    ground: Option<String>,
    unpaid_work: BTreeMap<String, bigint::Big>,
) -> Result<LevelRecord, DataError> {
    Ok(LevelRecord {
        ore_claim: None,
        ore_factor_pm: 1000,
        weight_pm: 1000,
        boat: None,
        boat_wear: crate::boat_wear::BoatWear::default(),
        paused: false,
        number: u32::try_from(number)
            .map_err(|_| missing_data("projection".into(), "level count overflow"))?,
        method: u32::try_from(method)
            .map_err(|_| missing_data("projection".into(), "method count overflow"))?,
        ground,
        paydays: MATURE_PAYDAYS,
        unpaid_work,
        upkeep_year: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        shear_month: upkeep::ShearMonth::default(),
        last_switch: None,
        byproduct_carries: BTreeMap::new(),
        paydays_at_pause: None,
        paused_month: None,
    })
}

/// What one level of `method` makes directly on `terrain` in a year.
pub(super) fn direct_output(
    rules: &Rules,
    building: &BuildingType,
    method: &Method,
    terrain: Option<&str>,
    quality_pm: &crate::FarmlandQuality,
) -> Result<LevelOutput, DataError> {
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
            terrain,
            quality_pm,
        )?;
        output.push((good_index, units));
    }
    Ok(output)
}

/// Whether `processor` beside the new herd level `herd` makes more of any good its recipes give, by the building's own
/// projection of the levels already recorded and that herd (CK-704).
fn processor_has_work(
    rules: &Rules,
    building: &BuildingType,
    records: &[LevelRecord],
    culture: &str,
    calendar: (u16, u8),
    herd: &HerdLevel,
    processor: usize,
) -> Result<bool, DataError> {
    let mut levels = records.to_vec();
    levels.push(opening_level(
        levels.len(),
        herd.method,
        herd.ground.clone(),
        BTreeMap::new(),
    )?);
    let without =
        opening_recipes::project(rules, building, &levels, culture, calendar.0, calendar.1)?;
    levels.push(opening_level(
        levels.len(),
        processor,
        None,
        BTreeMap::new(),
    )?);
    let with = opening_recipes::project(rules, building, &levels, culture, calendar.0, calendar.1)?;
    let made = |good: &str| {
        building.methods[processor]
            .recipes
            .iter()
            .any(|recipe| recipe.outputs_milli.contains_key(good))
    };
    Ok(rules
        .goods
        .iter()
        .zip(without.iter().zip(&with))
        .any(|(good, (without, with))| with > without && made(&good.id)))
}

/// Add to `output` and `removed` what a herding level and its processors change in the building's
/// yearly herd products, worked from the levels already recorded.
#[expect(
    clippy::too_many_arguments,
    reason = "A herd level's products depend on the building's records and calendar"
)]
fn add_herd_products(
    rules: &Rules,
    building: &BuildingType,
    records: &[LevelRecord],
    culture: &str,
    calendar: (u16, u8),
    level: &HerdLevel,
    output: &mut LevelOutput,
    removed: &mut LevelOutput,
) -> Result<(), DataError> {
    let before =
        opening_recipes::project(rules, building, records, culture, calendar.0, calendar.1)?;
    let mut after = records.to_vec();
    after.push(opening_level(
        after.len(),
        level.method,
        level.ground.clone(),
        BTreeMap::new(),
    )?);
    for processor in &level.companions {
        after.push(opening_level(
            after.len(),
            *processor,
            None,
            BTreeMap::new(),
        )?);
    }
    let after = opening_recipes::project(rules, building, &after, culture, calendar.0, calendar.1)?;
    for (good, (old, new)) in before.into_iter().zip(after).enumerate() {
        let (change, amount) = if new >= old {
            (&mut *output, new - old)
        } else {
            (&mut *removed, old - new)
        };
        let amount = u128::try_from(amount.to_integer())
            .map_err(|_| missing_data("projection".into(), "output overflow"))?;
        if amount != 0 {
            change.push((good, amount));
        }
    }
    Ok(())
}

/// What a butcher adds in a year to a building's herd products, and what it takes from them, by the building's own
/// projection of the levels already recorded.
fn butcher_products(
    rules: &Rules,
    building: &BuildingType,
    records: &[LevelRecord],
    culture: &str,
    calendar: (u16, u8),
    butcher: usize,
) -> Result<(LevelOutput, LevelOutput), DataError> {
    let before =
        opening_recipes::project(rules, building, records, culture, calendar.0, calendar.1)?;
    let mut levels = records.to_vec();
    levels.push(opening_level(levels.len(), butcher, None, BTreeMap::new())?);
    let after =
        opening_recipes::project(rules, building, &levels, culture, calendar.0, calendar.1)?;
    let (mut output, mut removed) = (LevelOutput::new(), LevelOutput::new());
    for (good, (old, new)) in before.into_iter().zip(after).enumerate() {
        let (change, amount) = if new >= old {
            (&mut output, new - old)
        } else {
            (&mut removed, old - new)
        };
        let amount = u128::try_from(amount.to_integer())
            .map_err(|_| missing_data("projection".into(), "output overflow"))?;
        if amount != 0 {
            change.push((good, amount));
        }
    }
    Ok((output, removed))
}

/// The ground of one more herd of `species`: the best grazing with room for it.
fn herd_ground(
    rules: &Rules,
    method: &Method,
    species: &str,
    budget: &land_claims::LandBudget,
) -> Option<String> {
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
    quality_pm: &crate::FarmlandQuality,
    assigned: &[u32],
    budget: Option<&land_claims::LandBudget>,
    units_left: u32,
    records: &[LevelRecord],
    culture: Option<&str>,
    calendar: (u16, u8),
    excluded_species: Option<&BTreeSet<String>>,
) -> Result<Vec<Candidate>, DataError> {
    let mut candidates = Vec::new();
    for (index, method) in building.methods.iter().enumerate() {
        if method.dug_by_the_day.is_some() || !water_access(land, &method.id) {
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
        if budget.is_some() && (!method.recipes.is_empty() || method.id == "butchering") {
            // Once the herds stand, a building without a butcher may take one for the food it makes of them (CK-724).
            let herds_stand = excluded_species.is_some_and(|excluded| {
                building
                    .methods
                    .iter()
                    .filter_map(|method| method.herding.as_ref())
                    .all(|species| excluded.contains(species))
            });
            if method.id == "butchering"
                && herds_stand
                && assigned[index] == 0
                && let Some(culture) = culture
            {
                let (output, removed) =
                    butcher_products(rules, building, records, culture, calendar, index)?;
                if !output.is_empty() {
                    candidates.push(Candidate {
                        index,
                        terrain: None,
                        output,
                        removed,
                        accompanies: Vec::new(),
                        cut: None,
                        burnt: None,
                    });
                }
            }
            continue;
        }
        let terrain = if let (Some(species), Some(budget)) = (&method.herding, budget) {
            herd_ground(rules, method, species, budget)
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
                quality_pm,
            ) else {
                continue;
            };
            Some(terrain)
        };
        if method.herding.is_some() && terrain.is_none() {
            continue;
        }
        let mut output = direct_output(rules, building, method, terrain.as_deref(), quality_pm)?;
        // A level on own ground is as it always was, except where that ground lies across the water (CK-740).
        let cut = if ["forest", "bog"].contains(&method.resource.as_str()) {
            let Some(level) = own_level(rules, land, method) else {
                continue;
            };
            for (_, units) in &mut output {
                *units = carried(*units, level.carriage.factor_pm);
            }
            Some(level).filter(|level| level.boat.is_some())
        } else {
            None
        };
        let mut removed = Vec::new();
        let mut accompanies = Vec::new();
        if let (Some(species), Some(culture)) = (&method.herding, culture) {
            let mut room = units_left - method.size_units;
            let mut level = HerdLevel {
                method: index,
                ground: terrain.clone(),
                companions: Vec::new(),
            };
            for (id, needed) in [
                (
                    "butchering",
                    rules.peoples.eats(culture, species)
                        && !gives_milk_or_wool(rules, Some(culture), species),
                ),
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
                    // A butcher with nothing worth butchering takes no unit; a later herd may bring one (CK-704).
                    && (id != "butchering"
                        || processor_has_work(
                            rules, building, records, culture, calendar, &level, processor,
                        )?)
                {
                    room -= building.methods[processor].size_units;
                    level.companions.push(processor);
                }
            }
            accompanies.clone_from(&level.companions);
            add_herd_products(
                rules,
                building,
                records,
                culture,
                calendar,
                &level,
                &mut output,
                &mut removed,
            )?;
        }
        if ["monastery", "nunnery"].contains(&building.id.as_str()) {
            let companion = match method.id.as_str() {
                "monastic_farming" | "nunnery_farming" => Some("brewing"),
                "beekeeping" => Some("mead_making"),
                _ => None,
            };
            if let Some(companion) = companion {
                let mut after = records.to_vec();
                after.push(opening_level(
                    after.len(),
                    index,
                    terrain.clone(),
                    BTreeMap::new(),
                )?);
                if let Some(companion_index) = building
                    .methods
                    .iter()
                    .position(|item| item.id == companion)
                    && assigned[companion_index] == 0
                    && building.methods[companion_index].size_units
                        <= units_left - method.size_units
                {
                    accompanies.push(companion_index);
                    after.push(opening_level(
                        after.len(),
                        companion_index,
                        None,
                        BTreeMap::new(),
                    )?);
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
            cut,
            burnt: None,
        });
    }
    Ok(candidates)
}

/// The levels of wood or turf that would take free cells: for each method with no candidate on the place's own ground.
fn candidates_beyond(
    site: &Site,
    candidates: &mut Vec<Candidate>,
    budget: Option<&land_claims::LandBudget>,
    free: &FreeGround,
    units_left: u32,
) -> Result<(), DataError> {
    let Some(budget) = budget else {
        return Ok(());
    };
    for (index, method) in site.building.methods.iter().enumerate() {
        if method.size_units > units_left
            || candidates.iter().any(|candidate| candidate.index == index)
        {
            continue;
        }
        let Some(cut) = free.level(method, budget) else {
            continue;
        };
        let mut output = direct_output(
            site.rules,
            site.building,
            method,
            Some(&method.resource),
            site.quality_pm,
        )?;
        for (_, units) in &mut output {
            *units = carried(*units, cut.carriage.factor_pm);
        }
        candidates.push(Candidate {
            index,
            terrain: Some(method.resource.clone()),
            output,
            removed: Vec::new(),
            accompanies: Vec::new(),
            cut: Some(cut),
            burnt: None,
        });
    }
    Ok(())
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
    quality_pm: &crate::FarmlandQuality,
) -> Result<BuildingAssignment, DataError> {
    let capacity_units = wanted
        .checked_mul(5)
        .ok_or_else(|| missing_data("projection".into(), "capacity overflow"))?;
    let site = Site {
        rules,
        building,
        quality_pm,
        culture: None,
        calendar: (1, 1),
    };
    let mut ground = Ground {
        land,
        sea: *remaining_sea,
        budget: None,
        free: None,
    };
    let mut placing = Placing::new(&site, capacity_units, &mut ground, None)?;
    placing.fill(&site, capacity_units, &mut ground, demand, None)?;
    placing.finish(&site)
}

/// A building of a place before its levels are placed.
pub(super) struct Opening<'a> {
    pub(super) kind: &'a str,
    pub(super) units: u32,
    pub(super) building: &'a BuildingType,
    pub(super) culture: Option<String>,
    /// The year and month its yearly output is worked to.
    pub(super) calendar: (u16, u8),
    pub(super) reserved_horse: Option<usize>,
    /// The species this building does not keep.
    pub(super) excluded_species: BTreeSet<String>,
}

impl Opening<'_> {
    pub(super) fn site<'a>(
        &'a self,
        rules: &'a Rules,
        quality_pm: &'a crate::FarmlandQuality,
    ) -> Site<'a> {
        Site {
            rules,
            building: self.building,
            quality_pm,
            culture: self.culture.as_deref(),
            calendar: self.calendar,
        }
    }

    /// The building's units, when it has a method that serves food.
    pub(super) fn food_units(&self) -> u64 {
        if self
            .building
            .methods
            .iter()
            .any(|method| method.serves == FOOD_NEED)
        {
            self.units.into()
        } else {
            0
        }
    }
}

/// The levels of a building that are fixed before the division of its other units.
#[derive(Clone, Debug, Default)]
pub(super) struct KeptLevels {
    /// Its herding levels, in the order they were placed.
    pub(super) herds: Vec<HerdLevel>,
    /// Whether it has a shearing level.
    pub(super) shearing: bool,
}

/// Whether `herds`, in the order of the rules' species, hold any sheep.
pub(super) fn keeps_sheep(rules: &Rules, herds: &[u64]) -> bool {
    rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .is_some_and(|index| herds[index] > 0)
}

/// Whether people of `culture` milk an animal or it is shorn. Such an animal is kept for its milk and wool, so its meat
/// is no reason to choose a herd of it (CK-724).
fn gives_milk_or_wool(rules: &Rules, culture: Option<&str>, animal: &str) -> bool {
    culture.is_some_and(|culture| rules.peoples.milks(culture, animal))
        || rules
            .herd_species
            .iter()
            .any(|species| species.animal == animal && !species.shearing_months.is_empty())
}

/// The buildings of `openings` as the start reads them while it chooses herds: only an animal that gives neither milk
/// nor wool is butchered.
fn buildings_for_choosing(rules: &Rules, openings: &[Opening]) -> Vec<BuildingType> {
    openings
        .iter()
        .map(|opening| {
            let mut building = opening.building.clone();
            for method in &mut building.methods {
                method.recipes.retain(|recipe| {
                    !matches!(&recipe.input, crate::RecipeInput::Butcher(animal)
                        if gives_milk_or_wool(rules, opening.culture.as_deref(), animal))
                });
            }
            building
        })
        .collect()
}

/// The `openings` with these `buildings` in place of their own.
fn openings_with<'a>(
    openings: &'a [Opening<'a>],
    buildings: &'a [BuildingType],
) -> Vec<Opening<'a>> {
    openings
        .iter()
        .zip(buildings)
        .map(|(opening, building)| Opening {
            kind: opening.kind,
            units: opening.units,
            building,
            culture: opening.culture.clone(),
            calendar: opening.calendar,
            reserved_horse: opening.reserved_horse,
            excluded_species: opening.excluded_species.clone(),
        })
        .collect()
}

/// The herding and shearing levels of each opening of a place, as the rule that shares every need's
/// levels evenly gives them. The whole place is placed by it on copies of its land and counts, and
/// nothing else of that placing is kept (CK-660). `herds` gives the heads a placed building opens with.
pub(super) fn kept_levels(
    rules: &Rules,
    openings: &[Opening],
    ground: &Ground,
    demand: &StartDemand,
    quality_pm: &crate::FarmlandQuality,
    herds: impl Fn(&Opening, &BuildingAssignment) -> Result<Vec<u64>, DataError>,
) -> Result<Vec<KeptLevels>, DataError> {
    let choosing = buildings_for_choosing(rules, openings);
    let openings = openings_with(openings, &choosing);
    let mut land = ground.land.clone();
    let mut budget = budget_copy(ground);
    let mut ground = Ground {
        land: &mut land,
        sea: ground.sea,
        budget: budget.as_mut(),
        free: ground.free.clone(),
    };
    let mut demand = demand.shared_evenly(rules);
    let mut placed = Vec::with_capacity(openings.len());
    for opening in &openings {
        let site = opening.site(rules, quality_pm);
        let mut placing = Placing::new(&site, opening.units, &mut ground, opening.reserved_horse)?;
        placing.fill(
            &site,
            opening.units,
            &mut ground,
            &mut demand,
            Some(&opening.excluded_species),
        )?;
        let reserved = usize::from(opening.reserved_horse.is_some());
        let kept = placing.herd_levels(opening.building, reserved);
        placed.push((opening, kept, placing.finish(&site)?));
    }
    // The shearers come after every building's other levels, as they do in the real placing.
    placed
        .into_iter()
        .map(|(opening, kept, mut assignment)| {
            let building = opening.building;
            if keeps_sheep(rules, &herds(opening, &assignment)?) {
                if assignment.used_units == opening.units {
                    trade_food_for_opening_shearing(
                        rules,
                        building,
                        &mut assignment,
                        ground.land,
                        ground.budget.as_deref_mut(),
                        quality_pm,
                    )?;
                }
                place_opening_shearing(rules, building, &mut assignment, opening.units, true)?;
            }
            Ok(KeptLevels {
                herds: kept,
                shearing: shearing_method(building)
                    .is_some_and(|index| assignment.method_levels[index] > 0),
            })
        })
        .collect()
}

/// Divide a place's units: the kept levels of every building first, then each building's other units in order.
pub(super) fn divide_place(
    rules: &Rules,
    openings: &[Opening],
    kept: Vec<KeptLevels>,
    ground: &mut Ground,
    demand: &mut StartDemand,
    quality_pm: &crate::FarmlandQuality,
) -> Result<Vec<Placing>, DataError> {
    let mut placings = Vec::with_capacity(openings.len());
    for (opening, kept) in openings.iter().zip(kept) {
        let site = opening.site(rules, quality_pm);
        let mut placing = Placing::new(&site, opening.units, ground, opening.reserved_horse)?;
        placing.place_kept(&site, kept, ground, demand)?;
        placings.push(placing);
    }
    let mut units_left = openings
        .iter()
        .zip(&placings)
        .map(|(opening, placing)| placing.free_units(opening))
        .sum::<u64>();
    for (opening, placing) in openings.iter().zip(&mut placings) {
        let site = opening.site(rules, quality_pm);
        let free = placing.free_units(opening);
        demand.begin_building(rules, free, units_left);
        units_left -= free;
        let herding = opening
            .building
            .methods
            .iter()
            .filter_map(|method| method.herding.clone())
            .collect();
        placing.fill(&site, opening.units, ground, demand, Some(&herding))?;
    }
    Ok(placings)
}

fn shearing_method(building: &BuildingType) -> Option<usize> {
    building
        .methods
        .iter()
        .position(|method| method.id == "shearing")
}

impl Placing {
    /// Begin a building of `unit_capacity`, with the horse level it reserves before every other level.
    pub(super) fn new(
        site: &Site,
        unit_capacity: u32,
        ground: &mut Ground,
        reserved_horse: Option<usize>,
    ) -> Result<Self, DataError> {
        let building = site.building;
        let mut placing = Self {
            assigned: vec![0; building.methods.len()],
            level_records: Vec::new(),
            used_land: 0,
            used_sea: 0,
            used_units: 0,
            output: BTreeMap::new(),
            cut_for_room: None,
        };
        let Some(index) = reserved_horse else {
            return Ok(placing);
        };
        let method = &building.methods[index];
        if method.size_units > unit_capacity {
            return Err(missing_data(
                "projection.horses".into(),
                "horse level exceeds capacity",
            ));
        }
        let cost = u64::from(method.herding_land_size.unwrap_or(0)) * 1000;
        ground
            .budget
            .as_deref_mut()
            .ok_or_else(|| missing_data("projection.horses".into(), "missing land budget"))?
            .claim_herd("pasture", cost)?;
        let fertility = ground
            .land
            .fertility_pm
            .get_mut("pasture")
            .ok_or_else(|| missing_data("projection.horses".into(), "missing pasture"))?;
        *fertility = fertility
            .checked_sub(cost)
            .ok_or_else(|| missing_data("projection.horses".into(), "pasture exhausted"))?;
        placing.used_units = method.size_units;
        placing.assigned[index] = 1;
        placing.used_land = u32::try_from(cost / 1000).unwrap_or(u32::MAX);
        placing.level_records.push(opening_level(
            0,
            index,
            Some("pasture".into()),
            BTreeMap::new(),
        )?);
        Ok(placing)
    }

    /// The herding levels chosen so far, without the first `reserved` levels: each with its ground
    /// and the processors placed with it, which are recorded right after it.
    pub(super) fn herd_levels(&self, building: &BuildingType, reserved: usize) -> Vec<HerdLevel> {
        let mut levels = Vec::<HerdLevel>::new();
        for record in self.level_records.iter().skip(reserved) {
            let method = record.method as usize;
            if building.methods[method].herding.is_some() {
                levels.push(HerdLevel {
                    method,
                    ground: record.ground.clone(),
                    companions: Vec::new(),
                });
            } else if ["butchering", "milking"].contains(&building.methods[method].id.as_str())
                && let Some(level) = levels.last_mut()
            {
                level.companions.push(method);
            }
        }
        levels
    }

    /// Place the kept levels as they stand, before any other level. They are not judged again. What
    /// the herds make is counted as the demand has it: whole in the trials, by the month in the real placing (CK-779).
    pub(super) fn place_kept(
        &mut self,
        site: &Site,
        kept: KeptLevels,
        ground: &mut Ground,
        demand: &mut StartDemand,
    ) -> Result<(), DataError> {
        for level in kept.herds {
            let mut output = direct_output(
                site.rules,
                site.building,
                &site.building.methods[level.method],
                level.ground.as_deref(),
                site.quality_pm,
            )?;
            let mut removed = Vec::new();
            if let Some(culture) = site.culture {
                add_herd_products(
                    site.rules,
                    site.building,
                    &self.level_records,
                    culture,
                    site.calendar,
                    &level,
                    &mut output,
                    &mut removed,
                )?;
            }
            let method = &site.building.methods[level.method];
            demand.provide_herd(site.rules, method, &output, &removed);
            self.place(
                site,
                Candidate {
                    index: level.method,
                    terrain: level.ground,
                    output,
                    removed,
                    accompanies: level.companions,
                    cut: None,
                    burnt: None,
                },
                ground,
            )?;
        }
        if let Some(index) = shearing_method(site.building).filter(|_| kept.shearing) {
            self.place(
                site,
                Candidate {
                    index,
                    terrain: None,
                    output: Vec::new(),
                    removed: Vec::new(),
                    accompanies: Vec::new(),
                    cut: None,
                    burnt: None,
                },
                ground,
            )?;
        }
        Ok(())
    }

    /// The units a food building has left for the division of the food work.
    pub(super) fn free_units(&self, opening: &Opening) -> u64 {
        opening.food_units().saturating_sub(self.used_units.into())
    }

    /// Give each unit left of `unit_capacity` a method, one level at a time (economy design §3.4).
    pub(super) fn fill(
        &mut self,
        site: &Site,
        unit_capacity: u32,
        ground: &mut Ground,
        demand: &mut StartDemand,
        excluded_species: Option<&BTreeSet<String>>,
    ) -> Result<(), DataError> {
        let (rules, building) = (site.rules, site.building);
        while self.used_units < unit_capacity {
            let (mut candidates, shares) =
                self.candidates(site, unit_capacity, ground, excluded_species)?;
            // Free bog is cut only for the year's fuel that wood in reach leaves unmet, under a raise too (CK-735).
            if let Some(free) = &ground.free
                && demand.fuel_lacking() > free.wood_in_reach
            {
                let units_left = unit_capacity - self.used_units;
                let budget = ground.budget.as_deref();
                candidates_beyond(site, &mut candidates, budget, free, units_left)?;
            }
            if demand.has_salt_pans() && ground.budget.is_some() {
                let units_left = unit_capacity - self.used_units;
                candidates.extend(salt_pans::candidates(
                    rules,
                    building,
                    ground.land,
                    units_left,
                )?);
            }
            let mut chosen = demand.choose(rules, building, &candidates, &shares);
            // Its own part gives no level: the building goes on to the whole place (CK-669).
            if chosen.is_none() && demand.go_to_whole() {
                chosen = demand.choose(rules, building, &candidates, &shares);
            }
            let mut raised = None;
            if chosen.is_none() {
                raised = Some(demand.raise(rules));
                chosen = demand.choose(rules, building, &candidates, &shares);
                if chosen.is_none() {
                    chosen = StartDemand::fallback(rules, building, &candidates);
                }
            }
            let Some(position) = chosen else {
                if let Some(before) = raised {
                    demand.undo(rules, before);
                }
                let had_room = |candidate: &Candidate| candidate.burnt.is_none();
                self.cut_for_room = Some(!candidates.iter().any(had_room));
                break;
            };
            let position = self.or_a_larger(
                site,
                unit_capacity,
                ground,
                demand,
                excluded_species,
                (&candidates, &shares),
                position,
            )?;
            let candidate = candidates
                .into_iter()
                .nth(position)
                .expect("the chosen candidate exists");
            if let Some(burnt) = &candidate.burnt {
                demand.provide_by_burning(&candidate.output, burnt);
            } else {
                demand.provide_by_month(
                    rules,
                    &building.methods[candidate.index],
                    &candidate.output,
                    &candidate.removed,
                );
            }
            self.place(site, candidate, ground)?;
        }
        Ok(())
    }

    /// What may be the next level of a building of `unit_capacity`, and the units (without a land budget
    /// the levels) each of its methods holds.
    fn candidates(
        &self,
        site: &Site,
        unit_capacity: u32,
        ground: &Ground,
        excluded_species: Option<&BTreeSet<String>>,
    ) -> Result<(Vec<Candidate>, Vec<u32>), DataError> {
        let candidates = level_candidates(
            site.rules,
            site.building,
            ground.land,
            ground.sea,
            site.quality_pm,
            &self.assigned,
            ground.budget.as_deref(),
            unit_capacity - self.used_units,
            &self.level_records,
            site.culture,
            site.calendar,
            excluded_species,
        )?;
        let shares = if ground.budget.is_some() {
            self.assigned
                .iter()
                .zip(&site.building.methods)
                .map(|(count, method)| count.saturating_mul(method.size_units))
                .collect()
        } else {
            self.assigned.clone()
        };
        Ok((candidates, shares))
    }

    /// The `chosen` candidate, or a larger one that it would shut out of the building's last units (CK-660).
    /// The larger one is taken if it adds at least as much food as the smaller levels that would fill its
    /// units, picked one after the other on copies.
    #[expect(
        clippy::too_many_arguments,
        reason = "A trial of the next picks needs all that a pick does"
    )]
    fn or_a_larger(
        &self,
        site: &Site,
        unit_capacity: u32,
        ground: &Ground,
        demand: &StartDemand,
        excluded_species: Option<&BTreeSet<String>>,
        (candidates, shares): (&[Candidate], &[u32]),
        chosen: usize,
    ) -> Result<usize, DataError> {
        let (rules, building) = (site.rules, site.building);
        // A pick for fuel stands, and so do salt pans. A food pick beside a candidate that adds food was made for the food it adds.
        if building.methods[candidates[chosen].index].serves != FOOD_NEED
            || candidates[chosen].burnt.is_some()
        {
            return Ok(chosen);
        }
        let units = |candidate: &Candidate| {
            std::iter::once(&candidate.index)
                .chain(&candidate.accompanies)
                .map(|method| building.methods[*method].size_units)
                .sum::<u32>()
        };
        let free = unit_capacity - self.used_units;
        let smaller = units(&candidates[chosen]);
        let shut_out = |candidate: &Candidate| {
            let units = units(candidate);
            units > smaller && units <= free && units > free - smaller
        };
        let Some(larger) = demand.best_food(rules, building, candidates, shares, shut_out) else {
            return Ok(chosen);
        };
        let provide = |demand: &mut StartDemand, candidate: &Candidate| {
            demand.provide_by_month(
                rules,
                &building.methods[candidate.index],
                &candidate.output,
                &candidate.removed,
            );
        };
        let mut with_larger = demand.clone();
        provide(&mut with_larger, &candidates[larger]);

        let mut land = ground.land.clone();
        let mut budget = budget_copy(ground);
        let mut ground = Ground {
            land: &mut land,
            sea: ground.sea,
            budget: budget.as_mut(),
            free: None,
        };
        let capacity = self.used_units + units(&candidates[larger]);
        let mut trial = self.clone();
        let mut with_smaller = demand.clone();
        let mut next = Some(candidates[chosen].clone());
        while let Some(candidate) = next {
            provide(&mut with_smaller, &candidate);
            trial.place(site, candidate, &mut ground)?;
            let (mut options, shares) =
                trial.candidates(site, capacity, &ground, excluded_species)?;
            next = with_smaller
                .best_food(rules, building, &options, &shares, |option| {
                    option.index != candidates[larger].index
                })
                .map(|position| options.swap_remove(position));
        }
        let larger_adds_more =
            demand.gain_to(rules, &with_larger) >= demand.gain_to(rules, &with_smaller);
        Ok(if larger_adds_more { larger } else { chosen })
    }

    /// Record a chosen level and the levels placed with it, and claim their land.
    fn place(
        &mut self,
        site: &Site,
        candidate: Candidate,
        ground: &mut Ground,
    ) -> Result<(), DataError> {
        let (rules, building) = (site.rules, site.building);
        let Candidate {
            index,
            terrain,
            output: level_output,
            removed,
            accompanies,
            cut,
            burnt: _,
        } = candidate;
        let method = &building.methods[index];
        self.used_units = self
            .used_units
            .checked_add(method.size_units)
            .ok_or_else(|| missing_data("projection".into(), "capacity overflow"))?;
        self.assigned[index] += 1;
        let mut record = opening_level(
            self.level_records.len(),
            index,
            terrain.clone(),
            seasonal_accounts(rules, building, method),
        )?;
        let mut own_cells = u64::from(method.cells_per_level.unwrap_or(0));
        if let Some(cut) = cut {
            if let (Some(free), Some(claim)) = (&mut ground.free, &cut.claim) {
                free.hold(claim);
            }
            own_cells = cut.own_cells;
            record.ore_claim = cut.claim;
            record.ore_factor_pm = cut.carriage.factor_pm;
            record.weight_pm = cut.carriage.weight_pm;
            record.boat = cut.boat;
        }
        self.level_records.push(record);
        for (good, units) in removed {
            let amount = u64::try_from(units)
                .map_err(|_| missing_data("projection".into(), "output overflow"))?;
            let existing = self.output.entry(rules.goods[good].id.clone()).or_default();
            *existing = existing.saturating_sub(amount);
        }
        for processor in accompanies {
            self.used_units = self
                .used_units
                .checked_add(building.methods[processor].size_units)
                .ok_or_else(|| missing_data("projection".into(), "capacity overflow"))?;
            self.assigned[processor] += 1;
            self.level_records.push(opening_level(
                self.level_records.len(),
                processor,
                None,
                BTreeMap::new(),
            )?);
        }
        if let Some(budget) = ground.budget.as_deref_mut() {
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
            } else if ["forest", "bog"].contains(&method.resource.as_str()) && own_cells > 0 {
                budget.claim_extraction(&method.resource, own_cells)?;
            }
        }
        if method.resource == "sea" {
            self.used_sea = self.used_sea.saturating_add(1);
        } else if method.resource == "usable_land" || method.herding.is_some() {
            let terrain = terrain.as_ref().expect("land method has terrain");
            let fertility = ground
                .land
                .fertility_pm
                .get_mut(terrain)
                .expect("selected terrain exists");
            let cost = if method.herding.is_some() {
                u64::from(method.herding_land_size.unwrap_or(0)) * 1000
            } else {
                u64::from(building.land_per_level) * 1000
            };
            *fertility -= cost;
            self.used_land = self
                .used_land
                .saturating_add(u32::try_from(cost / 1000).unwrap_or(u32::MAX));
        }
        for (good_index, units) in level_output {
            let produced = u64::try_from(units)
                .map_err(|_| missing_data("projection".to_owned(), "annual output exceeds u64"))?;
            let current = self
                .output
                .entry(rules.goods[good_index].id.clone())
                .or_default();
            *current = (*current).checked_add(produced).ok_or_else(|| {
                missing_data("projection".to_owned(), "annual output sum overflow")
            })?;
        }
        Ok(())
    }

    /// The placed building.
    pub(super) fn finish(self, site: &Site) -> Result<BuildingAssignment, DataError> {
        let (method_suitability, herd_grazing_sums) =
            derive_level_sums(site.rules, site.building, &self.level_records)?;
        Ok(BuildingAssignment {
            method_levels: self.assigned,
            level_records: self.level_records,
            method_suitability,
            herd_grazing_sums,
            used_land: self.used_land,
            used_sea: self.used_sea,
            used_units: self.used_units,
            output: self.output,
            cut_for_room: self.cut_for_room,
            fuel_hands: BTreeMap::new(),
        })
    }
}
