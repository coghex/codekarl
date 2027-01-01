//! Land limits.

use super::{
    BTreeMap, BuildingState, DataError, EconomyState, Method, PlaceState, Rules, missing_data,
    ore_claims,
};

/// Plain, derived cell counts supplied by the map adapter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LandCounts {
    /// All owned land cells by terrain key, excluding glaciers.
    pub land_cells: BTreeMap<String, u32>,
    /// Sum of fertility per-mille by terrain key, excluding glaciers.
    pub fertility_pm: BTreeMap<String, u64>,
    /// Independent material-layer amounts in thousandths of a cell.
    pub material_pm: BTreeMap<String, u64>,
    /// The shared map and this place's reach for outside bog ore, when a layer exists.
    pub ore_reach: Option<ore_claims::OreReach>,
    /// The free land that the animals of this and other places graze by day, held once for all of them (CK-880).
    pub commons: Option<std::sync::Arc<crate::common_grazing::Commons>>,
    /// Owned land cells whose fertility is above zero, excluding glaciers.
    pub fertile_cells: u32,
    /// Owned land cells whose fertility is above zero, by terrain.
    pub fertile_cells_by_terrain: BTreeMap<String, u32>,
    /// Sea cells in the catchment.
    pub sea: u32,
    /// Lake cells in the catchment.
    pub lake: u32,
    /// Sea cells adjacent to land.
    pub shore: u32,
    /// Shore cells adjacent to mountain.
    pub cliff: u32,
    /// A river segment crosses this catchment.
    pub river: bool,
    /// The centre lies on a small landmass touching the sea.
    pub marine_island: bool,
}

/// The fertility of a place's farm land: the mean of each kind of ground, and of all of them together.
///
/// These are figures of the map. They are made from the map's counts, never from a copy with the room of other levels taken off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FarmlandQuality {
    mean_pm: u16,
    by_ground: BTreeMap<String, u16>,
}

impl FarmlandQuality {
    /// The figures of a place's land, each floored once in per-mille.
    ///
    /// # Errors
    /// Refuses when a fertility sum exceeds `u64` or a mean exceeds `u16`.
    pub fn of(land: &LandCounts) -> Result<Self, DataError> {
        let mut by_ground = BTreeMap::new();
        for (ground, &cells) in &land.fertile_cells_by_terrain {
            if cells > 0 {
                let total = land.fertility_pm.get(ground).copied().unwrap_or(0);
                by_ground.insert(ground.clone(), mean_pm(total, cells)?);
            }
        }
        Ok(Self {
            mean_pm: mean_fertility(land)?,
            by_ground,
        })
    }

    /// The same figure on every ground, for a place without land data.
    #[must_use]
    pub const fn uniform(mean_pm: u16) -> Self {
        Self {
            mean_pm,
            by_ground: BTreeMap::new(),
        }
    }

    /// The quality of a level's own ground, in per-mille. A level without a ground, and a ground whose fertile cells are not
    /// counted, take the place's mean.
    #[must_use]
    pub fn on(&self, ground: Option<&str>) -> u16 {
        ground
            .and_then(|ground| self.by_ground.get(ground))
            .copied()
            .unwrap_or(self.mean_pm)
    }
}

fn mean_pm(total: u64, cells: u32) -> Result<u16, DataError> {
    u16::try_from(total / u64::from(cells))
        .map_err(|_| missing_data("map fertility".to_owned(), "mean fertility exceeds u16"))
}

/// Whether a water method may exist at this place. Water is never allocated.
#[must_use]
pub fn water_access(land: &LandCounts, method: &str) -> bool {
    match method {
        "sea_fishing" | "salt_boiling" => land.sea > 0,
        "river_fishing" => land.lake > 0 || land.river,
        "shore_gathering" => land.shore > 0,
        "seabird_fowling" => land.cliff > 0 || land.marine_island,
        "pond_fishing" => false,
        _ => true,
    }
}

/// Refuse saved water levels whose place no longer has their required access.
///
/// # Errors
/// Names the place and method when a saved level cannot exist there.
pub fn validate_water_access(
    rules: &Rules,
    lands: &BTreeMap<String, LandCounts>,
    state: &EconomyState,
) -> Result<(), String> {
    for place in &state.places {
        let waters = &place.waters;
        if waters.oily_share_pm > 1000
            || waters.rough_pm.len() != 12
            || waters.rough_pm.iter().any(|chance| *chance > 900)
            || !(50..=2000).contains(&waters.abundance_pm)
        {
            return Err(format!("place {}: invalid water conditions", place.id));
        }
        let land = lands.get(&place.id).cloned().unwrap_or_default();
        for building in &place.buildings {
            let Some(definition) = rules.buildings.iter().find(|def| def.id == building.kind)
            else {
                continue;
            };
            for record in &building.level_records {
                if let Some(method) = definition.methods.get(record.method as usize)
                    && !water_access(&land, &method.id)
                {
                    return Err(format!(
                        "place {} building {} level {}: no water access for {}",
                        place.id, building.kind, record.number, method.id
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Derive makeshift shelter from a location's owned land catchment.
///
/// # Errors
/// Returns a named data error when a terrain rate is missing or checked arithmetic overflows.
pub fn natural_shelter(rules: &Rules, land: &LandCounts) -> Result<u64, DataError> {
    let weighted = land
        .land_cells
        .iter()
        .try_fold(0_u128, |sum, (terrain, cells)| {
            let rate = rules.shelter_pm.get(terrain).ok_or_else(|| {
                missing_data(format!("shelter_pm.{terrain}"), "terrain rate is missing")
            })?;
            let part = u128::from(*cells)
                .checked_mul(u128::from(*rate))
                .ok_or_else(|| {
                    missing_data("housing.shelter".to_owned(), "shelter numerator overflow")
                })?;
            sum.checked_add(part).ok_or_else(|| {
                missing_data("housing.shelter".to_owned(), "shelter numerator overflow")
            })
        })?;
    u64::try_from(weighted / 1000)
        .map_err(|_| missing_data("housing.shelter".to_owned(), "shelter exceeds u64"))
}

/// Mean fertility of the land cells that can produce farm room, floored in ‰.
///
/// # Errors
/// Refuses when the fertility sum exceeds `u64` or the mean exceeds `u16`.
pub fn mean_fertility(land: &LandCounts) -> Result<u16, DataError> {
    if land.fertile_cells == 0 {
        return Ok(0);
    }
    let total = land
        .fertility_pm
        .values()
        .try_fold(0_u64, |sum, value| sum.checked_add(*value))
        .ok_or_else(|| missing_data("map fertility".to_owned(), "fertility sum overflow"))?;
    mean_pm(total, land.fertile_cells)
}

/// Derive maximum buildable area from the current map and development.
///
/// # Errors
/// Refuses missing terrain data or checked area overflow.
pub fn max_buildable_m2(
    rules: &Rules,
    development_pm: u32,
    land: &LandCounts,
) -> Result<u64, DataError> {
    let terrain_area = land
        .land_cells
        .iter()
        .try_fold(0_u128, |sum, (terrain, cells)| {
            let per_cell = rules.buildable_per_cell_m2.get(terrain).ok_or_else(|| {
                missing_data(
                    format!("buildable_per_cell_m2.{terrain}"),
                    "entry is missing",
                )
            })?;
            sum.checked_add(u128::from(*cells) * u128::from(*per_cell))
                .ok_or_else(|| missing_data("max_buildable".to_owned(), "land area overflow"))
        })?;
    let base = u128::from(rules.buildable_base_m2)
        .checked_add(terrain_area)
        .ok_or_else(|| missing_data("max_buildable".to_owned(), "base area overflow"))?;
    let area = base
        .checked_mul(u128::from(development_pm))
        .ok_or_else(|| missing_data("max_buildable".to_owned(), "development scaling overflow"))?
        / 1000;
    u64::try_from(area).map_err(|_| missing_data("max_buildable".to_owned(), "area exceeds u64"))
}

/// Sum developed building footprints in square metres.
///
/// # Errors
/// Refuses missing or overflowing footprint data.
pub fn building_footprint(rules: &Rules, buildings: &[BuildingState]) -> Result<u64, DataError> {
    buildings.iter().try_fold(0_u64, |sum, building| {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(|| {
                missing_data(format!("buildings.{}", building.kind), "definition missing")
            })?;
        let (table, count) = if definition.methods.is_empty() {
            (&rules.footprint_m2, building.levels)
        } else {
            (&rules.footprint_m2_per_unit, building.units)
        };
        let per = table.get(&building.kind).copied().ok_or_else(|| {
            missing_data(
                format!("footprint_m2.{}", building.kind),
                "entry is missing",
            )
        })?;
        let area = u64::try_from(per)
            .ok()
            .and_then(|v| v.checked_mul(u64::from(count)))
            .ok_or_else(|| {
                missing_data("footprint".into(), "footprint overflow or negative value")
            })?;
        sum.checked_add(area)
            .ok_or_else(|| missing_data("footprint".into(), "footprint sum overflow"))
    })
}

/// True when adding `extra_footprint_m2` leaves the place within both land limits.
///
/// # Errors
/// Refuses footprint overflow or missing map/footprint data.
pub fn can_build(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    extra_footprint_m2: u64,
) -> Result<bool, DataError> {
    let footprint = building_footprint(rules, &place.buildings)?;
    let proposed = footprint.checked_add(extra_footprint_m2).ok_or_else(|| {
        missing_data(
            format!("places.{}.footprint", place.id),
            "proposed footprint overflow",
        )
    })?;
    let cap = place
        .prepared_m2
        .min(max_buildable_m2(rules, place.development_pm, land)?);
    Ok(proposed <= cap)
}

/// The kind of ground with room for a level where it yields most, or for a herd grazes best.
///
/// `land` holds the room that is left and `quality` the map's figures, which the room taken does not change.
#[must_use]
pub fn choose_terrain(
    rules: &Rules,
    method: &Method,
    land: &LandCounts,
    fertility_needed: u64,
    quality: &FarmlandQuality,
) -> Option<String> {
    let mut best: Option<(u128, usize, String)> = None;
    for (index, terrain) in rules.terrain_order.iter().enumerate() {
        if method.herding.is_some() && !method.herding_terrain.contains(terrain) {
            continue;
        }
        if land.fertility_pm.get(terrain).copied().unwrap_or(0) < fertility_needed {
            continue;
        }
        let suitability = rules.suitability.get(terrain);
        let score = if let Some(species) = &method.herding {
            u128::from(
                rules
                    .grazing
                    .get(terrain)
                    .and_then(|values| values.get(species))
                    .copied()
                    .unwrap_or(0),
            ) * 1000
        } else {
            method
                .score_share_pm
                .iter()
                .fold(0_u128, |sum, (good, share)| {
                    let good_suit = suitability
                        .and_then(|values| values.get(good))
                        .copied()
                        .unwrap_or_else(|| {
                            suitability
                                .and_then(|values| values.get(&method.suitability))
                                .copied()
                                .unwrap_or(0)
                        });
                    sum + u128::from(*share) * u128::from(good_suit)
                })
                * if method.resource == "usable_land" {
                    u128::from(quality.on(Some(terrain)))
                } else {
                    1
                }
        };
        if best
            .as_ref()
            .is_none_or(|(old, old_index, _)| score > *old || (score == *old && index < *old_index))
        {
            best = Some((score, index, terrain.clone()));
        }
    }
    best.map(|(_, _, terrain)| terrain)
}
