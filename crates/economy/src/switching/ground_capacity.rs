//! Occupied ground, capacity and placement of candidate levels.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, LandCounts, LevelRecord, Method, PlaceState,
    Rules, WantedBase, choose_terrain, definition, missing_data, planned_ore_claims, wanted_base,
};

/// What the place's levels use, counted once for a look: the field room each ground gives up to usable-land levels (in
/// thousandths) and the cells each terrain gives up to forest and bog levels, whatever their methods are called. A level that is
/// tried leaves out its own.
#[derive(Clone)]
pub(super) struct Usage {
    pub(super) by_ground: BTreeMap<String, u64>,
    pub(super) cells: BTreeMap<String, u64>,
    pub(super) materials: BTreeMap<String, u64>,
}

/// The cells a forest or bog level takes.
pub(super) fn cells_of(method: &Method) -> u64 {
    u64::from(method.cells_per_level.unwrap_or(1))
}

impl Usage {
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
        let mut by_ground = BTreeMap::<String, u64>::new();
        let mut cells = BTreeMap::<String, u64>::new();
        let mut materials = BTreeMap::<String, u64>::new();
        for building in &place.buildings {
            let def = definition(rules, building)?;
            for record in &building.level_records {
                let method = &def.methods[record.method as usize];
                if method.herding.is_some() {
                    if let Some(ground) = &record.ground {
                        *by_ground.entry(ground.clone()).or_default() +=
                            u64::from(method.herding_land_size.unwrap_or(0)) * 1000;
                    }
                } else if method.resource == "forest" || method.resource == "bog" {
                    *cells.entry(method.resource.clone()).or_default() += cells_of(method);
                } else if crate::land_claims::MATERIALS.contains(&method.resource.as_str()) {
                    let amount = if method.id == "bog_ore_digging" {
                        record
                            .ore_claim
                            .as_ref()
                            .map_or(cells_of(method) * 1000, |claim| claim.local_pm)
                    } else {
                        cells_of(method) * 1000
                    };
                    *materials.entry(method.resource.clone()).or_default() += amount;
                }
                if method.herding.is_none()
                    && method.resource == "usable_land"
                    && let Some(ground) = &record.ground
                {
                    *by_ground.entry(ground.clone()).or_default() +=
                        u64::from(def.land_per_level) * 1000;
                }
            }
        }
        Ok(Self {
            by_ground,
            cells,
            materials,
        })
    }
}

/// A read-only place snapshot shared only until a switch changes that place.
pub(super) struct PlaceLookContext {
    pub(super) quality: crate::FarmlandQuality,
    pub(super) base: WantedBase,
    pub(super) usage: Usage,
    pub(super) eligibility: Option<(u16, u8)>,
    /// Keep the state each candidate would leave in the look (CK-541 §3.3).
    pub(super) collect_after: bool,
}

impl PlaceLookContext {
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        land: &LandCounts,
        jobs: &BTreeMap<String, u64>,
        month: u8,
        year: Option<u16>,
        prices: &[u64],
    ) -> Result<Self, DataError> {
        let quality = crate::FarmlandQuality::of(land)?;
        let base = wanted_base(
            rules,
            place,
            jobs,
            month,
            &quality,
            year.unwrap_or(1).max(1),
            prices,
        )?;
        let usage = Usage::new(rules, place)?;
        Ok(Self {
            quality,
            base,
            usage,
            eligibility: year.map(|year| (year, month)),
            collect_after: false,
        })
    }
}

/// Choose each destination after releasing all sources and reserving each earlier destination.
#[expect(
    clippy::too_many_lines,
    reason = "Ground selection shares one budget across the terrain types"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "The room left and the quality of the whole ground are separate figures."
)]
pub(super) fn capacity_grounds(
    rules: &Rules,
    def: &BuildingType,
    land: &LandCounts,
    quality: &crate::FarmlandQuality,
    usage: &Usage,
    sources: &[&LevelRecord],
    target: &Method,
    count: u64,
) -> Vec<Option<String>> {
    if !crate::water_access(land, &target.id) {
        return Vec::new();
    }
    let mut usage = usage.clone();
    let joint = rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .any(|method| method.herding.is_some());
    for record in sources {
        let method = &def.methods[record.method as usize];
        if method.herding.is_some() {
            if let Some(ground) = &record.ground {
                let used = usage.by_ground.entry(ground.clone()).or_default();
                *used =
                    used.saturating_sub(u64::from(method.herding_land_size.unwrap_or(0)) * 1000);
            }
        } else if method.resource == "usable_land" {
            if let Some(ground) = &record.ground {
                let used = usage.by_ground.entry(ground.clone()).or_default();
                *used = used.saturating_sub(u64::from(def.land_per_level) * 1000);
            }
        } else if ["forest", "bog"].contains(&method.resource.as_str()) {
            let used = usage.cells.entry(method.resource.clone()).or_default();
            *used = used.saturating_sub(cells_of(method));
        } else if crate::land_claims::MATERIALS.contains(&method.resource.as_str()) {
            let used = usage.materials.entry(method.resource.clone()).or_default();
            if method.id == "bog_ore_digging" {
                let local = record
                    .ore_claim
                    .as_ref()
                    .map_or(cells_of(method) * 1000, |claim| claim.local_pm);
                *used = used.saturating_sub(local);
            } else {
                let mut claim = crate::land_claims::MaterialClaims {
                    total: 0,
                    used: *used,
                };
                claim.release(cells_of(method));
                *used = claim.used;
            }
        }
    }
    let mut grounds = Vec::new();
    if target.id == "bog_ore_digging" && land.ore_reach.is_some() {
        for desired in 1..=count {
            let Ok(desired) = usize::try_from(desired) else {
                break;
            };
            if planned_ore_claims(land, &usage, sources, desired).is_none() {
                break;
            }
            grounds.push(None);
        }
        return grounds;
    }
    for _ in 0..count {
        if crate::land_claims::MATERIALS.contains(&target.resource.as_str()) {
            let used = usage.materials.entry(target.resource.clone()).or_default();
            let mut claim = crate::land_claims::MaterialClaims::new(
                land.material_pm.get(&target.resource).copied().unwrap_or(0),
            );
            claim.used = *used;
            if !claim.reserve(cells_of(target)) {
                break;
            }
            *used = claim.used;
            grounds.push(None);
            continue;
        }
        if joint {
            let claim = |ground: &str| crate::land_claims::TerrainClaims {
                cells: u64::from(land.land_cells.get(ground).copied().unwrap_or(0)),
                fertility: land.fertility_pm.get(ground).copied().unwrap_or(0),
                used_fertility: usage.by_ground.get(ground).copied().unwrap_or(0),
                extraction_cells: usage.cells.get(ground).copied().unwrap_or(0),
            };
            if let Some(species) = &target.herding {
                let cost = u64::from(target.herding_land_size.unwrap_or(0)) * 1000;
                let ground = rules
                    .terrain_order
                    .iter()
                    .enumerate()
                    .filter_map(|(index, ground)| {
                        if !target.herding_terrain.contains(ground)
                            || cost == 0
                            || !claim(ground).can_herd(cost)
                        {
                            return None;
                        }
                        let grazing = rules
                            .grazing
                            .get(ground)
                            .and_then(|values| values.get(species))
                            .copied()
                            .unwrap_or(0);
                        (grazing > 0).then_some((grazing, std::cmp::Reverse(index), ground.clone()))
                    })
                    .max()
                    .map(|(_, _, ground)| ground);
                let Some(ground) = ground else { break };
                *usage.by_ground.entry(ground.clone()).or_default() += cost;
                grounds.push(Some(ground));
                continue;
            }
            if target.resource == "forest" || target.resource == "bog" {
                let need = cells_of(target);
                if !claim(&target.resource).can_extract(need) {
                    break;
                }
                *usage.cells.entry(target.resource.clone()).or_default() += need;
                grounds.push(Some(target.resource.clone()));
                continue;
            }
            if target.resource == "usable_land" {
                let cost = u64::from(def.land_per_level) * 1000;
                let mut available = land.clone();
                for (ground, fertility) in &mut available.fertility_pm {
                    let terrain = claim(ground);
                    if terrain.can_crop(cost) {
                        *fertility = fertility.saturating_sub(terrain.used_fertility);
                    } else {
                        *fertility = 0;
                    }
                }
                let Some(ground) = choose_terrain(rules, target, &available, cost, quality) else {
                    break;
                };
                *usage.by_ground.entry(ground.clone()).or_default() += cost;
                grounds.push(Some(ground));
                continue;
            }
        }
        let ground = match target.resource.as_str() {
            "none" => None,
            "sea" if land.sea > 0 => None,
            "forest" | "bog" => {
                let used = usage.cells.entry(target.resource.clone()).or_default();
                let need = cells_of(target);
                if used.saturating_add(need)
                    > u64::from(land.land_cells.get(&target.resource).copied().unwrap_or(0))
                {
                    break;
                }
                *used += need;
                Some(target.resource.clone())
            }
            "usable_land" => {
                let mut available = land.clone();
                for (ground, used) in &usage.by_ground {
                    let room = available.fertility_pm.entry(ground.clone()).or_default();
                    *room = room.saturating_sub(*used);
                }
                let Some(ground) = choose_terrain(
                    rules,
                    target,
                    &available,
                    u64::from(def.land_per_level) * 1000,
                    quality,
                ) else {
                    break;
                };
                *usage.by_ground.entry(ground.clone()).or_default() +=
                    u64::from(def.land_per_level) * 1000;
                Some(ground)
            }
            _ => break,
        };
        grounds.push(ground);
    }
    grounds
}

pub(super) fn free_capacity(
    def: &BuildingType,
    building: &BuildingState,
) -> Result<u64, DataError> {
    if def.methods.len() != building.method_levels.len() {
        return Err(missing_data(
            "switch.capacity".into(),
            "method counts do not match",
        ));
    }
    let used = def
        .methods
        .iter()
        .zip(&building.method_levels)
        .try_fold(0_u64, |sum, (method, levels)| {
            sum.checked_add(u64::from(method.size_units) * u64::from(*levels))
        })
        .ok_or_else(|| missing_data("switch.capacity".into(), "capacity overflow"))?;
    u64::from(building.units)
        .checked_sub(used)
        .ok_or_else(|| missing_data("switch.capacity".into(), "used capacity exceeds units"))
}

#[expect(
    clippy::option_option,
    clippy::too_many_arguments,
    reason = "Outer none means no room, inner none a valid sea method; room and quality are separate figures."
)]
pub(super) fn target_ground(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    quality: &crate::FarmlandQuality,
    usage: &Usage,
    building_index: usize,
    level: &LevelRecord,
    method_index: usize,
) -> Result<Option<Option<String>>, DataError> {
    let building = &place.buildings[building_index];
    let def = definition(rules, building)?;
    let method = &def.methods[method_index];
    if !crate::water_access(land, &method.id) {
        return Ok(None);
    }
    if crate::land_claims::MATERIALS.contains(&method.resource.as_str()) {
        return Ok(
            capacity_grounds(rules, def, land, quality, usage, &[level], method, 1)
                .into_iter()
                .next(),
        );
    }
    if method.resource == "none" {
        return Ok(Some(None));
    }
    if method.resource == "sea" {
        return Ok((land.sea > 0).then_some(None));
    }
    let own_method = &def.methods[level.method as usize];
    if rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .any(|method| method.herding.is_some())
    {
        return Ok(
            capacity_grounds(rules, def, land, quality, usage, &[level], method, 1)
                .into_iter()
                .next(),
        );
    }
    if method.resource == "forest" || method.resource == "bog" {
        // The terrain's cells are shared by every method that takes them, whatever the method is called: the other levels' cells
        // are taken off, and the tried level gives back its own.
        let used = usage.cells.get(&method.resource).copied().unwrap_or(0)
            - if own_method.resource == method.resource {
                cells_of(own_method)
            } else {
                0
            };
        let supply = u64::from(land.land_cells.get(&method.resource).copied().unwrap_or(0));
        return Ok((used + cells_of(method) <= supply).then_some(Some(method.resource.clone())));
    }
    // The room every other usable-land level leaves: each ground's fertility less what they use, and no less than nothing.
    let mut remaining = land.clone();
    for (ground, used) in &usage.by_ground {
        let own = if own_method.resource == "usable_land" && level.ground.as_ref() == Some(ground) {
            u64::from(def.land_per_level) * 1000
        } else {
            0
        };
        let available = remaining.fertility_pm.entry(ground.clone()).or_default();
        *available = available.saturating_sub(used - own);
    }
    Ok(choose_terrain(
        rules,
        method,
        &remaining,
        u64::from(def.land_per_level) * 1000,
        quality,
    )
    .map(Some))
}
