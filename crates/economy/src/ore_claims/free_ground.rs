//! Free forest and bog beyond a place's own land, for levels that cut wood or turf (CK-734).
//!
//! A level fills its cells from the place's own ground first and then from the nearest unowned cells
//! on the same piece of land. The farther a cell, the less the level makes of it.

use std::collections::BTreeSet;

use serde::Deserialize;

use super::{OreClaim, OreReach, OutsideCell, SavedOreClaim, distance_beyond};

/// What one whole cell of forest or bog is worth in a claim.
pub const WHOLE_CELL_PM: u16 = 1_000;

/// How far beyond the edge of its land a place may cut, and where a cell yields half.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutsideReach {
    /// The farthest a cell may lie beyond the edge of the place's land, in metres.
    pub limit_m: u32,
    /// The distance beyond the edge at which a cell yields half, in metres.
    pub half_m: u32,
}

/// The kinds of ground that may be cut beyond a place's land; a kind without an entry is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct OutsideGround {
    /// Forest, for woodcutting.
    pub forest: Option<OutsideReach>,
    /// Bog, for turf cutting.
    pub bog: Option<OutsideReach>,
    /// The farthest islanders cross the water to cut, one way, in metres (CK-740).
    pub water_limit_m: u32,
    /// The farthest free land may lie beyond the edge of a place's land for its animals to graze there by day, in metres (CK-880).
    pub grazing_limit_m: u32,
}

impl Default for OutsideGround {
    fn default() -> Self {
        Self {
            forest: None,
            bog: None,
            water_limit_m: 30_000,
            grazing_limit_m: 1000,
        }
    }
}

impl OutsideGround {
    /// The ground a method takes whole cells of beyond the place's land, and how far it reaches.
    /// Pig keeping takes a forest's fertility and no cells, so it reaches none.
    #[must_use]
    pub fn reach_of(&self, method: &crate::Method) -> Option<(CutGround, OutsideReach)> {
        method.cells_per_level?;
        let ground = CutGround::named(&method.resource)?;
        let reach = match ground {
            CutGround::Forest => self.forest,
            CutGround::Bog => self.bog,
        }?;
        Some((ground, reach))
    }

    /// The first entry with a limit or a half of nothing.
    pub(crate) fn empty_entry(&self) -> Option<&'static str> {
        [("forest", self.forest), ("bog", self.bog)]
            .into_iter()
            .find(|(_, reach)| reach.is_some_and(|reach| reach.limit_m == 0 || reach.half_m == 0))
            .map(|(name, _)| name)
            .or_else(|| (self.water_limit_m == 0).then_some("water_limit_m"))
            .or_else(|| (self.grazing_limit_m == 0).then_some("grazing_limit_m"))
    }
}

/// A kind of ground a level takes whole cells of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutGround {
    /// Forest.
    Forest,
    /// Bog.
    Bog,
}

impl CutGround {
    /// The kind of ground of a terrain or resource name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "forest" => Some(Self::Forest),
            "bog" => Some(Self::Bog),
            _ => None,
        }
    }
}

/// The map's forest and bog and its pieces of land; empty where no ground is cut beyond a place's land.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CutMap {
    /// The kind of each cell, owned or not.
    pub ground: Vec<Option<CutGround>>,
    /// The piece of land of each cell; 0 for sea and lake.
    pub pieces: Vec<u32>,
}

/// The cells of land that no place owns within `limit_m` of the edge of this place's land and reached without a boat, each with its
/// distance from the place in metres.
pub(crate) fn free_land_at(reach: &OreReach, limit_m: u32) -> Vec<(usize, u32)> {
    let Some(piece) = reach.piece else {
        return Vec::new();
    };
    let (grid, site) = (&reach.grid, reach.site);
    let limit = u128::from(site.catchment_metres) + u128::from(limit_m);
    let mut cells = Vec::new();
    grid.scan(site, u128::from(limit_m), |index, x, y| {
        if grid.unowned_land[index] && grid.cut.pieces.get(index) == Some(&piece) {
            let (dx, dy) = (x - i64::from(site.x), y - i64::from(site.y));
            let metres = distance_beyond(dx, dy, site.row_scale, 0, limit);
            cells.extend(metres.map(|metres| (index, metres)));
        }
    });
    cells
}

impl OreReach {
    /// Whether this place may cut beyond its own land without a boat.
    /// A place whose way to its piece of land crosses the water has no piece here.
    #[must_use]
    pub fn cuts_beyond(&self) -> bool {
        self.piece.is_some()
    }

    /// The cell at an index, when it is free ground of this kind for the place.
    #[must_use]
    pub fn free_cell(
        &self,
        index: usize,
        ground: CutGround,
        reach: OutsideReach,
    ) -> Option<OutsideCell> {
        let width = usize::try_from(self.grid.width).ok().filter(|&w| w > 0)?;
        let x = i64::try_from(index % width).ok()?;
        let y = i64::try_from(index / width).ok()?;
        self.free_cell_at(index, x, y, ground, reach)
    }

    fn free_cell_at(
        &self,
        index: usize,
        x: i64,
        y: i64,
        ground: CutGround,
        reach: OutsideReach,
    ) -> Option<OutsideCell> {
        let piece = self.piece?;
        let grid = &self.grid;
        if !*grid.unowned_land.get(index)?
            || *grid.cut.ground.get(index)? != Some(ground)
            || *grid.cut.pieces.get(index)? != piece
        {
            return None;
        }
        Some(OutsideCell {
            index,
            ore_pm: WHOLE_CELL_PM,
            carry_metres: distance_beyond(
                x - i64::from(self.site.x),
                y - i64::from(self.site.y),
                self.site.row_scale,
                self.site.catchment_metres,
                u128::from(reach.limit_m),
            )?,
        })
    }

    /// Every free cell of this kind for the place, held or not: the nearest first, then the lower index.
    #[must_use]
    pub fn free_cells(&self, ground: CutGround, reach: OutsideReach) -> Vec<OutsideCell> {
        if !self.cuts_beyond() {
            return Vec::new();
        }
        let mut cells = Vec::new();
        self.grid
            .scan(self.site, u128::from(reach.limit_m), |index, x, y| {
                cells.extend(self.free_cell_at(index, x, y, ground, reach));
            });
        cells.sort_unstable_by_key(|cell| (cell.carry_metres, cell.index));
        cells
    }
}

/// Plan up to `count` levels of `need` cells each: own whole cells while `own_fits` holds for all the plan's
/// own cells together, then the next of `nearest`. Stops before the first level that cannot be filled.
#[must_use]
pub fn plan_cuts(
    need: u64,
    count: u64,
    own_fits: impl Fn(u64) -> bool,
    mut nearest: impl Iterator<Item = OutsideCell>,
) -> Vec<OreClaim> {
    let mut claims = Vec::new();
    let mut own_taken = 0_u64;
    for _ in 0..count {
        let own = (1..=need)
            .rev()
            .find(|&own| own_fits(own_taken.saturating_add(own)))
            .unwrap_or(0);
        let Ok(missing) = usize::try_from(need - own) else {
            break;
        };
        // `take(0)` asks the iterator for nothing, so a level on own ground never searches the map.
        let mut cells: Vec<_> = nearest.by_ref().take(missing).collect();
        if cells.len() < missing {
            break;
        }
        cells.sort_unstable_by_key(|cell| cell.index);
        own_taken = own_taken.saturating_add(own);
        claims.push(OreClaim {
            local_pm: own * u64::from(WHOLE_CELL_PM),
            cells,
        });
    }
    claims
}

/// Rebuild one written claim of a move's level of `need` cells, or name the rule it breaks. A move takes no ground across
/// the water.
///
/// # Errors
/// Returns the failed rule.
pub fn check_cut(
    claim: &SavedOreClaim,
    need: u64,
    place: &OreReach,
    ground: CutGround,
    reach: OutsideReach,
) -> Result<OreClaim, &'static str> {
    if check_amounts(claim, need)? > 0 && place.own_across(ground) {
        return Err("a move onto own ground across the water");
    }
    let cells = claim
        .cells
        .iter()
        .map(|&index| place.free_cell(usize::try_from(index).ok()?, ground, reach))
        .collect::<Option<Vec<_>>>()
        .ok_or("outside cell is not free ground for the place")?;
    Ok(OreClaim {
        local_pm: claim.local_pm,
        cells,
    })
}

/// The own cells of a written claim that makes exactly a level of `need` cells, or the rule it breaks.
pub(super) fn check_amounts(claim: &SavedOreClaim, need: u64) -> Result<u64, &'static str> {
    let whole = u64::from(WHOLE_CELL_PM);
    if !claim.cells.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err("outside cells are not sorted and unique");
    }
    if !claim.local_pm.is_multiple_of(whole) {
        return Err("own amount is not in whole cells");
    }
    let own = claim.local_pm / whole;
    let outside = u64::try_from(claim.cells.len()).map_err(|_| "claim overflows")?;
    if own.checked_add(outside) != Some(need) {
        return Err("claim does not make exactly the level's cells");
    }
    Ok(own)
}

/// Rebuild the entries of a pending move into `count` levels, or name the rule they break.
/// It does not ask who holds the cells: the 1st of the month settles that.
///
/// # Errors
/// Returns the failed rule.
pub fn check_cut_plan(
    claims: &[SavedOreClaim],
    count: usize,
    need: u64,
    place: &OreReach,
    ground: CutGround,
    reach: OutsideReach,
) -> Result<Vec<OreClaim>, &'static str> {
    if claims.len() != count {
        return Err("claim count does not match destinations");
    }
    if claims.iter().all(|claim| claim.cells.is_empty()) {
        return Err("no destination of the plan takes a free cell");
    }
    let mut seen = BTreeSet::new();
    if !claims
        .iter()
        .flat_map(|claim| &claim.cells)
        .all(|cell| seen.insert(*cell))
    {
        return Err("repeated cell in plan");
    }
    claims
        .iter()
        .map(|claim| check_cut(claim, need, place, ground, reach))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
