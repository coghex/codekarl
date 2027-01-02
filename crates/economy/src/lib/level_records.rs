//! The levels of a building, shared between the copies of its state until one of them is written to.

use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

use crate::LevelRecord;
use crate::construction_rules::BuildingType;
use crate::core_errors::DataError;
use crate::herd_capacity::herd_supplies;
use crate::method_rules::Method;
use crate::rules_data::{Rules, missing_data};
use crate::{bigint, land_claims};
use std::collections::BTreeMap;

/// A building's levels. Most copies of a place are only read, and the levels are the largest part of one: a copy shares them, and the first
/// writer of a shared list makes its own.
#[derive(Clone, Default)]
pub struct LevelRecords(Arc<Vec<LevelRecord>>);

impl Deref for LevelRecords {
    type Target = Vec<LevelRecord>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for LevelRecords {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

impl PartialEq for LevelRecords {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Eq for LevelRecords {}

// As the list prints, which the digest of a state's trace goes by.
impl std::fmt::Debug for LevelRecords {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<Vec<LevelRecord>> for LevelRecords {
    fn from(records: Vec<LevelRecord>) -> Self {
        Self(Arc::new(records))
    }
}

impl FromIterator<LevelRecord> for LevelRecords {
    fn from_iter<I: IntoIterator<Item = LevelRecord>>(records: I) -> Self {
        records.into_iter().collect::<Vec<_>>().into()
    }
}

impl<'a> IntoIterator for &'a LevelRecords {
    type Item = &'a LevelRecord;
    type IntoIter = std::slice::Iter<'a, LevelRecord>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut LevelRecords {
    type Item = &'a mut LevelRecord;
    type IntoIter = std::slice::IterMut<'a, LevelRecord>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

/// How well the ground suits a method, in parts of a thousand.
#[must_use]
pub fn method_suitability_pm(
    rules: &Rules,
    building: &BuildingType,
    method: &Method,
    good_id: &str,
    terrain: Option<&str>,
) -> u16 {
    let suitability = if method.resource == "none"
        || land_claims::MATERIALS.contains(&method.resource.as_str())
    {
        1000_u128
    } else if herd_supplies(rules, building, good_id) {
        // Preserve the authored startup estimate for outputs supplied by this herd.
        750_u128
    } else if method.resource == "sea" {
        1000_u128
    } else {
        terrain
            .and_then(|key| rules.suitability.get(key))
            .and_then(|values| {
                values
                    .get(good_id)
                    .or_else(|| values.get(&method.suitability))
            })
            .copied()
            .unwrap_or(0)
            .into()
    };
    u16::try_from(suitability).unwrap_or(0)
}

/// What a producing building knows as sums, derived from its level records: the suitability of each method for each of its goods
/// (each level's own, on its own ground, added up) and the grazing of each species (each level's ground, added up).
///
/// # Errors
/// Returns a [`DataError`] when a record names no method of `building`, or a sum overflows.
pub fn derive_level_sums(
    rules: &Rules,
    building: &BuildingType,
    records: &[LevelRecord],
) -> Result<(Vec<Vec<u64>>, Vec<u64>), DataError> {
    let mut method_suitability = vec![vec![0_u64; rules.goods.len()]; building.methods.len()];
    let mut herd_grazing_sums = vec![0_u64; rules.herd_species.len()];
    for record in records {
        let index = usize::try_from(record.method).unwrap_or(usize::MAX);
        let method = building.methods.get(index).ok_or_else(|| {
            missing_data(
                format!("buildings.{}.levels", building.id),
                "level record names no method",
            )
        })?;
        let ground = record.ground.as_deref();
        for good_id in method.annual_output.keys().filter(|_| !record.paused) {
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
            let suitability = method_suitability_pm(rules, building, method, good_id, ground);
            method_suitability[index][good_index] = method_suitability[index][good_index]
                .checked_add(u64::from(suitability))
                .ok_or_else(|| missing_data("projection".to_owned(), "suitability sum overflow"))?;
        }
        if let Some(ground) = ground {
            for (species, animal) in rules.herd_species.iter().enumerate() {
                if method.herding.as_deref() != Some(animal.animal.as_str()) {
                    continue;
                }
                let grazing = rules
                    .grazing
                    .get(ground)
                    .and_then(|values| values.get(&animal.animal))
                    .copied()
                    .unwrap_or(0);
                herd_grazing_sums[species] = herd_grazing_sums[species]
                    .checked_add(u64::from(grazing))
                    .ok_or_else(|| {
                        missing_data(
                            "projection.grazing".to_owned(),
                            "grazing suitability sum overflow",
                        )
                    })?;
            }
        }
    }
    Ok((method_suitability, herd_grazing_sums))
}

/// The empty accounts of a level for the crops of its method that are paid by the season.
#[must_use]
pub fn seasonal_accounts(
    rules: &Rules,
    building: &BuildingType,
    method: &Method,
) -> BTreeMap<String, bigint::Big> {
    method
        .annual_output
        .keys()
        .filter(|good| method.grows && !herd_supplies(rules, building, good))
        .map(|good| (good.clone(), bigint::Big::default()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_shares_the_levels_until_one_is_written_to() {
        let level = crate::tests::level(0, 0, None, 3);
        let first = LevelRecords::from(vec![level.clone()]);
        let mut second = first.clone();
        assert!(Arc::ptr_eq(&first.0, &second.0));
        assert_eq!(second[0], level);
        assert!(
            Arc::ptr_eq(&first.0, &second.0),
            "reading makes no copy of them"
        );
        second[0].paused = true;
        assert!(!Arc::ptr_eq(&first.0, &second.0));
        assert_eq!(first[..], [level]);
        assert_ne!(first, second);
        assert_eq!(format!("{first:?}"), format!("{:?}", &first[..]));
    }
}
