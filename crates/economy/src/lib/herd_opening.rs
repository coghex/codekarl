//! Herd opening.

use super::{BuildingType, DataError, Deserialize, LandCounts, Rules, missing_data};

/// Parameters for the seeded opening herd distribution.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdOpening {
    /// Chance per mille of keeping pigs and sheep.
    pub keep_pm: u16,
    /// Court sizes separating the three chances.
    pub court_thresholds: [u64; 2],
    /// Horse keeping chances by court size.
    pub court_chances: [u16; 3],
    /// Divisor of the grazing bonus.
    pub grazing_divisor: i64,
    /// Inclusive per-mille spread bounds.
    pub spread: [u64; 2],
    /// Demesne rank multiplier per mille.
    pub demesne_rank_pm: u64,
    /// Minimum head per farming level.
    pub floor_per_level: u64,
}

impl Default for HerdOpening {
    fn default() -> Self {
        Self {
            keep_pm: 750,
            court_thresholds: [40, 80],
            court_chances: [250, 500, 750],
            grazing_divisor: 4,
            spread: [500, 1500],
            demesne_rank_pm: 1500,
            floor_per_level: 1,
        }
    }
}

// Length-prefix each identifier to keep keys independent of list order and unambiguous.
pub(crate) fn herd_draw(seed: u64, keys: &[&str]) -> u64 {
    let mut h = seed ^ 0xcbf2_9ce4_8422_2325;
    for key in keys {
        for byte in (key.len() as u64)
            .to_le_bytes()
            .iter()
            .chain(key.as_bytes())
        {
            h = (h ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h = h.wrapping_add(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

pub(super) fn owned_horse_grazing(rules: &Rules, land: &LandCounts) -> Option<u64> {
    let (weighted, cells) =
        land.land_cells
            .iter()
            .fold((0_u128, 0_u128), |(weighted, total), (terrain, cells)| {
                let grazing = rules
                    .grazing
                    .get(terrain)
                    .and_then(|values| values.get("horses"))
                    .copied()
                    .unwrap_or(0);
                (
                    weighted + u128::from(*cells) * u128::from(grazing),
                    total + u128::from(*cells),
                )
            });
    (cells != 0).then(|| u64::try_from(weighted / cells).expect("weighted grazing fits u64"))
}

pub(super) fn horse_keep_chance(opening: &HerdOpening, people: u64, grazing: u64) -> u64 {
    let base = if people >= opening.court_thresholds[1] {
        opening.court_chances[2]
    } else if people >= opening.court_thresholds[0] {
        opening.court_chances[1]
    } else {
        opening.court_chances[0]
    };
    let bonus = (i128::from(grazing) - 500).div_euclid(i128::from(opening.grazing_divisor));
    u64::try_from((i128::from(base) + bonus).clamp(0, 1000)).expect("clamped")
}

#[expect(
    clippy::too_many_arguments,
    reason = "The opening draw is keyed by the building and its place context."
)]
pub(super) fn opening_herds(
    rules: &Rules,
    levels: &[u32],
    building: &BuildingType,
    grazing: &[u64],
    seed: u64,
    place: &str,
    _people: u64,
    always: bool,
) -> Result<Vec<u64>, DataError> {
    let o = &rules.herd_opening;
    rules
        .herd_species
        .iter()
        .enumerate()
        .map(|(i, species)| {
            let farming: u64 = building
                .methods
                .iter()
                .zip(levels)
                .filter(|(method, _)| method.herding.as_deref() == Some(species.animal.as_str()))
                .map(|(_, count)| u64::from(*count))
                .sum();
            let base_room = building.herds.get(&species.animal).map_or(0, |c| c.maximum);
            let maximum = grazing[i].checked_mul(base_room).ok_or_else(|| {
                missing_data(
                    format!("buildings.{}.herds.{}", building.id, species.animal),
                    "maximum overflow",
                )
            })? / 1000;
            if maximum == 0 || farming == 0 {
                return Ok(0);
            }
            let g = grazing[i] / farming;
            let draw = |purpose| herd_draw(seed, &[place, &building.id, &species.animal, purpose]);
            let kept = match species.animal.as_str() {
                "cattle" => true,
                "horses" => building.id == "demesne" && always,
                _ => draw("keep") % 1000 < u64::from(o.keep_pm),
            };
            if !kept {
                return Ok(0);
            }
            let spread = o.spread[0] + draw("spread") % (o.spread[1] - o.spread[0] + 1);
            let rank = if building.id == "demesne" {
                o.demesne_rank_pm
            } else {
                1000
            };
            let count = [
                u128::from(maximum),
                u128::from(rules.herd_start_share[0]),
                u128::from(u64::midpoint(1000, g)),
                u128::from(spread),
                u128::from(rank),
            ]
            .into_iter()
            .try_fold(1_u128, u128::checked_mul)
            .ok_or_else(|| missing_data("herd_opening".to_owned(), "product overflow"))?
                / (u128::from(rules.herd_start_share[1]) * 1_000_000_000);
            Ok(u64::try_from(count.min(u128::from(maximum)).max(u128::from(
                farming.saturating_mul(o.floor_per_level).min(maximum),
            )))
            .expect("bounded by maximum"))
        })
        .collect()
}

#[cfg(test)]
pub(super) fn herd_counts(
    rules: &Rules,
    method_levels: &[u32],
    building: &BuildingType,
) -> Result<Vec<u64>, DataError> {
    let farming_levels = building
        .methods
        .iter()
        .zip(method_levels)
        .filter(|(method, _)| ["usable_land", "forest", "bog"].contains(&method.resource.as_str()))
        .try_fold(0_u64, |total, (_, levels)| {
            total.checked_add(u64::from(*levels))
        })
        .ok_or_else(|| {
            missing_data(
                format!("buildings.{}.herds", building.id),
                "farming level sum overflow",
            )
        })?;
    rules
        .herd_species
        .iter()
        .map(|species| {
            let start = building
                .herds
                .get(&species.animal)
                .map_or(0, |capacity| capacity.maximum);
            farming_levels
                .checked_mul(start)
                .and_then(|maximum| maximum.checked_mul(rules.herd_start_share[0]))
                .map(|scaled| scaled / rules.herd_start_share[1])
                .ok_or_else(|| {
                    missing_data(
                        format!("buildings.{}.herds.{}", building.id, species.animal),
                        "starting herd count overflow",
                    )
                })
        })
        .collect()
}
