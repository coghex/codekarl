//! The land of a place, and the ground beyond it that it may use.

use crate::core_errors::DataError;
use crate::method_rules::Method;
use crate::rules_data::{Rules, missing_data};
use crate::state_records::moves::SavedOreClaim;
use serde::Deserialize;
use std::collections::BTreeMap;

pub(crate) const CELL_METRES: u128 = 839;

pub(crate) const SCALE: u128 = 1 << 16;

pub(crate) const OUTSIDE_LIMIT_METRES: u128 = 5_000;

/// The least ore of a cell, in thousandths, that a place may take beyond its land.
pub const MINIMUM_ORE_PM: u16 = 447;

pub(crate) const CLAIM_PM: u64 = 4_000;

pub(crate) const CARRY_HALF_DISTANCE_METRES: u32 = 2_000;

/// An eligible, unowned ore cell and its distance beyond the place's range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutsideCell {
    /// Row-major index in the map.
    pub index: usize,
    /// Decoded iron-ore value in thousandths of a cell.
    pub ore_pm: u16,
    /// Whole metres beyond the place's own catchment.
    pub carry_metres: u32,
}

/// A complete claim: local value first, then whole outside cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OreClaim {
    /// Local amount assigned to this level.
    pub local_pm: u64,
    /// Outside cells, sorted by index for saving.
    pub cells: Vec<OutsideCell>,
}

/// Rebuild a complete claim from this place's currently eligible outside cells.
#[must_use]
pub fn restore_claim(saved: &SavedOreClaim, eligible: &[OutsideCell]) -> Option<OreClaim> {
    if !saved.cells.windows(2).all(|pair| pair[0] < pair[1]) {
        return None;
    }
    let mut amount = saved.local_pm;
    let mut cells = Vec::with_capacity(saved.cells.len());
    for index in &saved.cells {
        let index = usize::try_from(*index).ok()?;
        let cell = *eligible.iter().find(|cell| cell.index == index)?;
        amount = amount.checked_add(u64::from(cell.ore_pm))?;
        cells.push(cell);
    }
    (amount >= CLAIM_PM).then_some(OreClaim {
        local_pm: saved.local_pm,
        cells,
    })
}

/// One standing level holding outside cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OreHolder {
    /// Scenario-order place index.
    pub place: usize,
    /// Building index within the place.
    pub building: usize,
    /// Stable level number.
    pub level: u32,
}

/// Sparse holders and local use reconstructed from the standing level records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OreHolders {
    /// Only cells currently held are stored, for ore, wood and turf alike.
    pub cells: BTreeMap<u32, OreHolder>,
    /// Local ore used by each place's standing levels. Own forest and bog are counted in the place's land budget.
    pub local_used: BTreeMap<usize, u64>,
    /// Local ore claim assigned to each standing level, including zero-local claims.
    pub local_by_holder: BTreeMap<OreHolder, u64>,
}

impl OreHolders {
    /// Hold what a standing level's record claims. Returns false when a cell or the level is held already.
    pub(crate) fn hold_record(&mut self, holder: OreHolder, record: &crate::LevelRecord) -> bool {
        let Some(claim) = &record.ore_claim else {
            return true;
        };
        // A level that cuts wood or turf names its ground, and an ore level has none.
        if record.ground.is_none() {
            if self
                .local_by_holder
                .insert(holder, claim.local_pm)
                .is_some()
            {
                return false;
            }
            let used = self.local_used.entry(holder.place).or_default();
            let Some(sum) = used.checked_add(claim.local_pm) else {
                return false;
            };
            *used = sum;
        }
        self.hold_cells(holder, &claim.cells)
    }

    /// Hold cells for one level. Returns false when one of them is held already.
    #[must_use]
    pub fn hold_cells(&mut self, holder: OreHolder, cells: &[u32]) -> bool {
        cells
            .iter()
            .all(|cell| self.cells.insert(*cell, holder).is_none())
    }

    /// Atomically reserve a complete, eligible claim against earlier holders and local use.
    #[must_use]
    pub fn reserve(
        &mut self,
        holder: OreHolder,
        saved: &SavedOreClaim,
        local_total: u64,
        eligible: &[OutsideCell],
    ) -> bool {
        if self.local_by_holder.contains_key(&holder)
            || restore_claim(saved, eligible).is_none()
            || saved.cells.iter().any(|cell| self.cells.contains_key(cell))
        {
            return false;
        }
        let used = self.local_used.get(&holder.place).copied().unwrap_or(0);
        let Some(next) = used.checked_add(saved.local_pm) else {
            return false;
        };
        if next > local_total {
            return false;
        }
        self.local_by_holder.insert(holder, saved.local_pm);
        for &cell in &saved.cells {
            self.cells.insert(cell, holder);
        }
        if next > 0 {
            self.local_used.insert(holder.place, next);
        }
        true
    }

    /// Reserve every destination together, or leave all holders and local amounts unchanged.
    #[must_use]
    pub fn reserve_all(
        &mut self,
        destinations: &[(OreHolder, SavedOreClaim)],
        local_total: u64,
        eligible: &[OutsideCell],
    ) -> bool {
        let mut next = self.clone();
        for (holder, claim) in destinations {
            if !next.reserve(*holder, claim, local_total, eligible) {
                return false;
            }
        }
        *self = next;
        true
    }

    /// Replace one place's holders after a move renumbers its records.
    /// Returns false without changing the map if the new records duplicate any holder or cell.
    #[must_use]
    pub fn refresh_place(&mut self, place_index: usize, place: &crate::PlaceState) -> bool {
        let mut next = self.clone();
        next.cells.retain(|_, holder| holder.place != place_index);
        next.local_by_holder
            .retain(|holder, _| holder.place != place_index);
        next.local_used.remove(&place_index);
        for (building_index, building) in place.buildings.iter().enumerate() {
            for record in &building.level_records {
                let holder = OreHolder {
                    place: place_index,
                    building: building_index,
                    level: record.number,
                };
                if !next.hold_record(holder, record) {
                    return false;
                }
            }
        }
        *self = next;
        true
    }

    /// Release a level's claim only when all of its cells and local amount are still held.
    #[must_use]
    pub fn release(&mut self, holder: OreHolder, saved: &SavedOreClaim) -> bool {
        if self.local_by_holder.get(&holder) != Some(&saved.local_pm)
            || self
                .cells
                .values()
                .filter(|owner| **owner == holder)
                .count()
                != saved.cells.len()
            || saved
                .cells
                .iter()
                .any(|cell| self.cells.get(cell) != Some(&holder))
        {
            return false;
        }
        let used = self.local_used.get(&holder.place).copied().unwrap_or(0);
        let Some(next) = used.checked_sub(saved.local_pm) else {
            return false;
        };
        self.local_by_holder.remove(&holder);
        for cell in &saved.cells {
            self.cells.remove(cell);
        }
        if next == 0 {
            self.local_used.remove(&holder.place);
        } else {
            self.local_used.insert(holder.place, next);
        }
        true
    }
}

/// The immutable map of ore, forest and bog shared by places; eligibility excludes all owned and water cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OreGrid {
    /// Width of the row-major map.
    pub width: u32,
    /// Height of the row-major map.
    pub height: u32,
    /// Decoded ore values by map cell; all nothing on a map without an ore layer.
    pub ore_pm: Vec<u16>,
    /// True only for land outside every place's catchment.
    pub unowned_land: Vec<bool>,
    /// The forest and bog that may be cut beyond places' land, and the pieces of land.
    pub cut: CutMap,
}

/// The immutable map and place geometry supplied by the map adapter, for all that a place takes beyond its land.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OreReach {
    /// Shared map data, held once rather than copied for every place.
    pub grid: std::sync::Arc<OreGrid>,
    /// This place's position and range.
    pub site: OreSite,
    /// The piece of land this place may cut wood and turf on without a boat; none when the water lies between, or on a map
    /// without them.
    pub piece: Option<u32>,
    /// What an island place cuts across the water; none for every other place.
    pub across: Option<std::sync::Arc<AcrossWater>>,
    /// Scenario-order place index.
    pub place: usize,
    /// Snapshot of standing holders for this look; pending plans do not reserve cells.
    pub holders: std::sync::Arc<OreHolders>,
}

/// A place's position and scale on the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OreSite {
    /// Zero-based column in the grid.
    pub x: u32,
    /// Zero-based row in the grid.
    pub y: u32,
    /// Fixed-point ground scale at the place's row.
    pub row_scale: u32,
    /// Place's own catchment radius in metres.
    pub catchment_metres: u32,
}

impl OreGrid {
    /// Find eligible cells by scanning only the bounding box of the place's extended range.
    /// Returns `None` for malformed grid dimensions or a place outside the grid.
    #[must_use]
    pub fn nearby(&self, site: OreSite) -> Option<Vec<OutsideCell>> {
        if self.ore_pm.len() != self.unowned_land.len() {
            return None;
        }
        let mut candidates = Vec::new();
        self.scan(site, OUTSIDE_LIMIT_METRES, |index, x, y| {
            candidates.extend(outside_cell(
                index,
                x - i64::from(site.x),
                y - i64::from(site.y),
                site.row_scale,
                site.catchment_metres,
                self.ore_pm[index],
                self.unowned_land[index],
            ));
        })?;
        Some(candidates)
    }

    /// Visit each cell of the bounding box of a place's range and a limit beyond it, row by row: its index, column and row.
    /// Returns `None` for malformed grid dimensions or a place outside the grid.
    pub(crate) fn scan(
        &self,
        site: OreSite,
        limit_metres: u128,
        mut visit: impl FnMut(usize, i64, i64),
    ) -> Option<()> {
        let width = usize::try_from(self.width).ok()?;
        let height = usize::try_from(self.height).ok()?;
        let count = width.checked_mul(height)?;
        if self.unowned_land.len() != count
            || site.x >= self.width
            || site.y >= self.height
            || site.row_scale == 0
        {
            return None;
        }
        let radius = u128::from(site.catchment_metres) + limit_metres;
        let scale = u128::from(site.row_scale) * CELL_METRES;
        let extent = (radius * SCALE).div_ceil(scale);
        let extent = u32::try_from(extent).unwrap_or(u32::MAX);
        let x0 = site.x.saturating_sub(extent);
        let y0 = site.y.saturating_sub(extent);
        let x1 = site.x.saturating_add(extent).min(self.width - 1);
        let y1 = site.y.saturating_add(extent).min(self.height - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let index = usize::try_from(y)
                    .ok()?
                    .checked_mul(width)?
                    .checked_add(usize::try_from(x).ok()?)?;
                visit(index, i64::from(x), i64::from(y));
            }
        }
        Some(())
    }
}

/// Return an eligible cell using the same exact squared boundary as map catchments.
#[must_use]
pub fn outside_cell(
    index: usize,
    dx: i64,
    dy: i64,
    row_scale: u32,
    catchment_metres: u32,
    ore_pm: u16,
    unowned_land: bool,
) -> Option<OutsideCell> {
    if !unowned_land || ore_pm < MINIMUM_ORE_PM {
        return None;
    }
    Some(OutsideCell {
        index,
        ore_pm,
        carry_metres: distance_beyond(dx, dy, row_scale, catchment_metres, OUTSIDE_LIMIT_METRES)?,
    })
}

/// Whole metres beyond the edge of a place's land, or `None` past the exact squared limit.
pub(crate) fn distance_beyond(
    dx: i64,
    dy: i64,
    row_scale: u32,
    catchment_metres: u32,
    limit_metres: u128,
) -> Option<u32> {
    let x = u128::from(dx.unsigned_abs()) * CELL_METRES;
    let y = u128::from(dy.unsigned_abs()) * CELL_METRES;
    let squared = x
        .checked_mul(x)?
        .checked_add(y.checked_mul(y)?)?
        .checked_mul(u128::from(row_scale).pow(2))?;
    let radius = u128::from(catchment_metres) + limit_metres;
    if squared > radius.pow(2) * SCALE.pow(2) {
        return None;
    }
    let metres = squared.isqrt() / SCALE;
    u32::try_from(metres.saturating_sub(u128::from(catchment_metres))).ok()
}

impl OreClaim {
    /// Save only the local amount and ordered cell indices.
    #[must_use]
    pub fn saved(&self) -> Option<SavedOreClaim> {
        Some(SavedOreClaim {
            local_pm: self.local_pm,
            cells: self
                .cells
                .iter()
                .map(|cell| u32::try_from(cell.index))
                .collect::<Result<_, _>>()
                .ok()?,
        })
    }

    /// The exact whole-per-mille weighted carrying factor of this complete ore claim.
    #[must_use]
    pub fn carry_factor_pm(&self) -> u16 {
        self.factor_pm(CARRY_HALF_DISTANCE_METRES)
    }

    /// The exact whole-per-mille weighted factor of this claim, where a cell yields half at `half_metres` beyond the edge.
    #[must_use]
    pub fn factor_pm(&self, half_metres: u32) -> u16 {
        mean_factor_pm(
            half_metres,
            std::iter::once((self.local_pm, 0)).chain(
                self.cells
                    .iter()
                    .map(|cell| (u64::from(cell.ore_pm), cell.carry_metres)),
            ),
        )
    }
}

/// The mean weight of amounts at their distances in whole metres, in thousandths, where one yields half at `half_metres`.
pub(crate) fn mean_factor_pm(half_metres: u32, amounts: impl Iterator<Item = (u64, u32)>) -> u16 {
    let half = u64::from(half_metres);
    let (mut weight, mut amount) = (0_u128, 0_u128);
    for (value, metres) in amounts {
        let value = u128::from(value);
        weight += value * u128::from(1_000 * half / (half + u64::from(metres)));
        amount += value;
    }
    if amount == 0 {
        return 0;
    }
    u16::try_from(weight / amount).unwrap_or(1000)
}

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
    pub fn reach_of(&self, method: &Method) -> Option<(CutGround, OutsideReach)> {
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

/// One value for each kind of ground that is cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByGround<T> {
    /// Forest.
    pub forest: T,
    /// Bog.
    pub bog: T,
}

impl<T> ByGround<T> {
    /// The value of a kind of ground.
    #[must_use]
    #[inline]
    pub fn of(&self, ground: CutGround) -> &T {
        match ground {
            CutGround::Forest => &self.forest,
            CutGround::Bog => &self.bog,
        }
    }

    /// The value of a kind of ground, to change.
    pub fn of_mut(&mut self, ground: CutGround) -> &mut T {
        match ground {
            CutGround::Forest => &mut self.forest,
            CutGround::Bog => &mut self.bog,
        }
    }
}

/// What the travel rules say of a crossing: the paces of each class of boat, and the time to load or land.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrossingRules {
    /// Boarding or landing, in thousandths of an hour.
    pub transfer_thousandths: u64,
    /// The paces of each class of water, by its name.
    pub paces: BTreeMap<String, BoatPace>,
}

/// The paces of a class of boat, in metres an hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoatPace {
    /// At sea.
    pub sea: u64,
    /// On a lake.
    pub lough: u64,
}

impl CrossingRules {
    /// The crossings the travel rules allow: a class without a pace for both waters makes none.
    pub(crate) fn of(travel: &ck_sim::travel::TravelRules) -> Self {
        Self {
            transfer_thousandths: travel.transfer_thousandths,
            paces: travel
                .profiles
                .values()
                .filter_map(|profile| {
                    let (sea, lough) = (profile.sea?, profile.lough?);
                    (sea > 0 && lough > 0)
                        .then_some((profile.water_class.clone()?, BoatPace { sea, lough }))
                })
                .collect(),
        }
    }
}

/// A boat's trip from an island place to where its people cut, and back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossing {
    /// Thousandths of an hour under way, out empty and back full.
    pub under_way: u64,
    /// Thousandths of an hour for the whole trip, with boarding and landing at both ends.
    pub trip: u64,
}

impl Crossing {
    /// The trip over so many metres of sea and of lake by a class of boat; none for a class without its paces.
    #[must_use]
    pub fn over(rules: &Rules, class: &str, sea_m: u64, lake_m: u64) -> Option<Self> {
        let crossings = rules.crossings.as_ref()?;
        let pace = crossings.paces.get(class)?;
        let out = sea_m
            .checked_mul(1000)?
            .div_ceil(pace.sea)
            .checked_add(lake_m.checked_mul(1000)?.div_ceil(pace.lough))?;
        let kept = 1000_u64
            .checked_sub(u64::from(rules.expedition.full_load_slowing_pm))
            .filter(|kept| *kept > 0)?;
        let under_way = out.checked_add(out.checked_mul(1000)?.div_ceil(kept))?;
        Some(Self {
            under_way,
            trip: crossings
                .transfer_thousandths
                .checked_mul(4)?
                .checked_add(under_way)?,
        })
    }
}

/// A free cell across the water, for one class of boat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellAcross {
    /// Row-major index in the map.
    pub index: usize,
    /// Whole metres over land.
    pub land_metres: u32,
    /// The way over the water.
    pub crossing: Crossing,
}

/// What one class of boat reaches from an island place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassAcross {
    /// The class of water.
    pub class: String,
    /// The crossing to the place's own ground of each kind, where this class has one.
    pub own: ByGround<Option<Crossing>>,
    /// The free cells of each kind across the water, by their index.
    pub cells: ByGround<Vec<CellAcross>>,
}

/// What an island place cuts across the water.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AcrossWater {
    /// Whether the place's own ground of each kind lies across the water.
    pub own: ByGround<bool>,
    /// What each class of boat reaches, in the network's order of classes.
    pub classes: Vec<ClassAcross>,
}

/// The free land of the map that animals can walk to from a place and back in a day, each cell once. It stands as long as the map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commons {
    /// Cells alike in terrain, in the places that reach them and in whose weather they have, added up.
    pub rows: Vec<Row>,
    /// The row and the fertility of each cell, by its index on the map.
    pub cells: BTreeMap<u32, (u32, u16)>,
}

/// Ground of one terrain that the same places reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The terrain of its cells.
    pub terrain: String,
    /// The places that reach it, in the order of their ids.
    pub places: Vec<String>,
    /// The place whose weather it has: the nearest, or the first by id among equals.
    pub weather: String,
    /// The fertility of its cells in sum, in thousandths.
    pub fertility_pm: u64,
}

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
    pub ore_reach: Option<OreReach>,
    /// The free land that the animals of this and other places graze by day, held once for all of them (CK-880).
    pub commons: Option<std::sync::Arc<Commons>>,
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
    #[inline]
    pub fn on(&self, ground: Option<&str>) -> u16 {
        ground
            .and_then(|ground| self.by_ground.get(ground))
            .copied()
            .unwrap_or(self.mean_pm)
    }
}

pub(crate) fn mean_pm(total: u64, cells: u32) -> Result<u16, DataError> {
    u16::try_from(total / u64::from(cells))
        .map_err(|_| missing_data("map fertility".to_owned(), "mean fertility exceeds u16"))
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
