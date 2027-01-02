//! Shared fertility and extraction claims on one terrain.

use std::collections::BTreeMap;

use crate::{DataError, LandCounts, missing_data};

/// The resources that are dug from a layer of the ground.
pub const MATERIALS: [&str; 5] = [
    "clay",
    "fieldstone",
    "quality_stone",
    "limestone",
    "iron_ore",
];

/// A material layer is a separate budget measured in thousandths of a cell.
pub struct MaterialClaims {
    pub(crate) total: u64,
    /// What is claimed, in thousandths of a cell.
    pub used: u64,
}

impl MaterialClaims {
    /// A layer of so many thousandths of a cell, with nothing claimed.
    #[must_use]
    pub fn new(total: u64) -> Self {
        Self { total, used: 0 }
    }

    /// Claim whole cells, if the layer still has them. Says whether it had.
    pub fn reserve(&mut self, cells: u64) -> bool {
        let Some(next) = cells
            .checked_mul(1000)
            .and_then(|n| self.used.checked_add(n))
        else {
            return false;
        };
        if next > self.total {
            return false;
        }
        self.used = next;
        true
    }

    pub(crate) fn release(&mut self, cells: u64) {
        self.used = self.used.saturating_sub(cells.saturating_mul(1000));
    }
}

/// All claims on a terrain before the proposed pick.
#[derive(Clone, Debug, Default)]
pub struct TerrainClaims {
    /// The cells of the terrain.
    pub cells: u64,
    /// The fertility of the free cells together.
    pub fertility: u64,
    /// The fertility that herds and crops have claimed.
    pub used_fertility: u64,
    /// The cells that are dug or cut in.
    pub extraction_cells: u64,
}

/// Shared claims across all the buildings placed at one location.
#[derive(Clone)]
pub struct LandBudget {
    /// The claims on each terrain.
    pub terrains: BTreeMap<String, TerrainClaims>,
}

impl LandBudget {
    /// A place whose land nobody has claimed yet.
    #[must_use]
    pub fn new(land: &LandCounts) -> Self {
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

    /// Claim `fertility` of a terrain for a herd.
    ///
    /// # Errors
    /// Returns an error for an unknown terrain or one without that much left.
    pub fn claim_herd(&mut self, terrain: &str, fertility: u64) -> Result<(), DataError> {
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

    /// Claim `fertility` of a terrain for a crop.
    ///
    /// # Errors
    /// Returns an error for an unknown terrain or one without that much left.
    pub fn claim_crop(&mut self, terrain: &str, fertility: u64) -> Result<(), DataError> {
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

    /// Claim `cells` of a terrain to dig or cut in.
    ///
    /// # Errors
    /// Returns an error for an unknown terrain or one without that many left.
    pub fn claim_extraction(&mut self, terrain: &str, cells: u64) -> Result<(), DataError> {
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
    #[must_use]
    pub fn can_herd(&self, fertility: u64) -> bool {
        self.can_crop(fertility)
    }

    /// What the claims leave of the fertility, times the cells.
    #[inline]
    #[must_use]
    pub fn unclaimed(&self) -> u128 {
        let cells = u128::from(self.cells);
        let uncut = cells.saturating_sub(self.extraction_cells.into());
        (u128::from(self.fertility) * uncut).saturating_sub(u128::from(self.used_fertility) * cells)
    }

    /// A crop level takes fertility left by all other terrain claims.
    #[must_use]
    pub fn can_crop(&self, fertility: u64) -> bool {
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
    #[must_use]
    pub fn can_extract(&self, cells: u64) -> bool {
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
    use super::{MaterialClaims, TerrainClaims};

    #[test]
    fn material_budgets_are_independent_and_release_exact_thousandths() {
        let mut claims = MaterialClaims::new(4002);
        assert!(claims.reserve(2));
        assert!(claims.reserve(2));
        assert!(!claims.reserve(2));
        claims.release(2);
        assert!(claims.reserve(2));
        let mut other_layer = MaterialClaims::new(2000);
        assert!(other_layer.reserve(2));
        assert!(!other_layer.reserve(1));
        assert!(!MaterialClaims::new(3999).reserve(4));
    }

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
