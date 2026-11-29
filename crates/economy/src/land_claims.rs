//! Shared fertility and extraction claims on one terrain.

use std::collections::BTreeMap;

use crate::{DataError, LandCounts, missing_data};

/// All claims on a terrain before the proposed pick.
#[derive(Clone, Debug, Default)]
pub(crate) struct TerrainClaims {
    pub(crate) cells: u64,
    pub(crate) fertility: u64,
    pub(crate) used_fertility: u64,
    pub(crate) extraction_cells: u64,
}

/// Shared claims across all the buildings placed at one location.
pub(crate) struct LandBudget {
    pub(crate) terrains: BTreeMap<String, TerrainClaims>,
}

impl LandBudget {
    pub(crate) fn new(land: &LandCounts) -> Self {
        let terrains = land
            .land_cells
            .iter()
            .map(|(name, cells)| {
                (
                    name.clone(),
                    TerrainClaims {
                        cells: u64::from(*cells),
                        fertility: land.fertility_pm.get(name).copied().unwrap_or(0),
                        ..TerrainClaims::default()
                    },
                )
            })
            .collect();
        Self { terrains }
    }

    pub(crate) fn claim_herd(&mut self, terrain: &str, fertility: u64) -> Result<(), DataError> {
        let item = self
            .terrains
            .get_mut(terrain)
            .ok_or_else(|| missing_data("land.claim".into(), "unknown terrain"))?;
        if !item.can_herd(fertility) {
            return Err(missing_data("land.claim".into(), "herding exceeds terrain"));
        }
        item.used_fertility += fertility;
        Ok(())
    }

    pub(crate) fn claim_crop(&mut self, terrain: &str, fertility: u64) -> Result<(), DataError> {
        let item = self
            .terrains
            .get_mut(terrain)
            .ok_or_else(|| missing_data("land.claim".into(), "unknown terrain"))?;
        if !item.can_crop(fertility) {
            return Err(missing_data("land.claim".into(), "crop exceeds terrain"));
        }
        item.used_fertility += fertility;
        Ok(())
    }

    pub(crate) fn claim_extraction(&mut self, terrain: &str, cells: u64) -> Result<(), DataError> {
        let item = self
            .terrains
            .get_mut(terrain)
            .ok_or_else(|| missing_data("land.claim".into(), "unknown terrain"))?;
        if !item.can_extract(cells) {
            return Err(missing_data(
                "land.claim".into(),
                "extraction exceeds terrain",
            ));
        }
        item.extraction_cells += cells;
        Ok(())
    }
}

impl TerrainClaims {
    /// A herding level takes fertility-equivalents from the shared budget.
    pub(crate) fn can_herd(&self, fertility: u64) -> bool {
        self.can_crop(fertility)
    }

    /// A crop level takes fertility left by all other terrain claims.
    pub(crate) fn can_crop(&self, fertility: u64) -> bool {
        if self.cells == 0 || self.fertility == 0 {
            return false;
        }
        let used = u128::from(self.used_fertility) + u128::from(fertility);
        used.checked_mul(u128::from(self.cells))
            .and_then(|value| {
                value.checked_add(u128::from(self.extraction_cells) * u128::from(self.fertility))
            })
            .is_some_and(|value| value <= u128::from(self.fertility) * u128::from(self.cells))
    }

    /// Wood and turf share the same terrain with crops and herds.
    pub(crate) fn can_extract(&self, cells: u64) -> bool {
        let next = u128::from(self.extraction_cells) + u128::from(cells);
        if self.fertility == 0 {
            return self.used_fertility == 0 && next <= u128::from(self.cells);
        }
        next.checked_mul(u128::from(self.fertility))
            .and_then(|value| {
                value.checked_add(u128::from(self.used_fertility) * u128::from(self.cells))
            })
            .is_some_and(|value| value <= u128::from(self.fertility) * u128::from(self.cells))
    }
}

#[cfg(test)]
mod tests {
    use super::TerrainClaims;

    #[test]
    fn claims_hold_in_both_orders_and_preserve_wood() {
        let mut terrain = TerrainClaims {
            cells: 10,
            fertility: 5000,
            used_fertility: 2000,
            extraction_cells: 4,
        };
        assert!(!terrain.can_herd(2000));
        assert!(!terrain.can_crop(2000));
        assert!(!terrain.can_extract(3));
        terrain.extraction_cells = 2;
        assert!(terrain.can_herd(2000));
        assert!(terrain.can_crop(2000));
        terrain.used_fertility = 4001;
        assert!(!terrain.can_herd(2000));
    }

    #[test]
    fn infertile_forest_allows_wood_but_not_herding() {
        let terrain = TerrainClaims {
            cells: 2,
            fertility: 0,
            used_fertility: 0,
            extraction_cells: 0,
        };
        assert!(!terrain.can_herd(2000));
        assert!(!terrain.can_crop(2000));
        assert!(terrain.can_extract(2));
    }

    #[test]
    fn configured_land_cost_controls_admission() {
        let terrain = TerrainClaims {
            cells: 10,
            fertility: 5000,
            used_fertility: 0,
            extraction_cells: 8,
        };
        assert!(terrain.can_crop(1000));
        assert!(!terrain.can_crop(2000));
        assert!(terrain.can_herd(1000));
        assert!(!terrain.can_herd(2000));
    }
}
