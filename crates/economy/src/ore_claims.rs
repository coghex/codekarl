//! Exact outside-ore eligibility, ordering and carrying costs.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use ck_sim::{Canonical, CanonicalError, Reader};

const CELL_METRES: u128 = 839;
const SCALE: u128 = 1 << 16;
const OUTSIDE_LIMIT_METRES: u128 = 5_000;
const MINIMUM_ORE_PM: u16 = 447;
const CLAIM_PM: u64 = 4_000;
const CARRY_HALF_DISTANCE_METRES: u64 = 2_000;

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

/// The part of a claim saved with a level or a destination in a pending move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedOreClaim {
    /// Locally owned ore assigned to the level.
    pub local_pm: u64,
    /// Outside cell indices in ascending order.
    pub cells: Vec<u32>,
}

impl Canonical for SavedOreClaim {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.local_pm.encode(out)?;
        self.cells.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            local_pm: u64::decode(input)?,
            cells: Vec::decode(input)?,
        })
    }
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

/// A pending plan has one complete, eligible claim per destination and no repeated cells.
/// It deliberately does not consult current holders or other plans.
#[must_use]
pub fn valid_pending_claims(
    saved: &[SavedOreClaim],
    destinations: usize,
    eligible: &[OutsideCell],
) -> bool {
    if saved.len() != destinations {
        return false;
    }
    let mut used = BTreeSet::new();
    saved.iter().all(|claim| {
        restore_claim(claim, eligible).is_some()
            && claim.cells.iter().all(|cell| used.insert(*cell))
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
    /// Only cells currently held are stored.
    pub cells: BTreeMap<u32, OreHolder>,
    /// Local value used by each place's standing levels.
    pub local_used: BTreeMap<usize, u64>,
    /// Local claim assigned to each standing level, including zero-local claims.
    pub local_by_holder: BTreeMap<OreHolder, u64>,
}

/// Reconstruct global standing holders in scenario order for a look or settlement.
pub(crate) fn standing_holders(
    places: &[crate::PlaceState],
    lands: &BTreeMap<String, crate::LandCounts>,
) -> Option<OreHolders> {
    let mut holders = OreHolders::default();
    for place in places {
        let Some(reach) = lands
            .get(&place.id)
            .and_then(|land| land.ore_reach.as_ref())
        else {
            continue;
        };
        for (building, state) in place.buildings.iter().enumerate() {
            for record in &state.level_records {
                let Some(claim) = &record.ore_claim else {
                    continue;
                };
                let holder = OreHolder {
                    place: reach.place,
                    building,
                    level: record.number,
                };
                if holders
                    .local_by_holder
                    .insert(holder, claim.local_pm)
                    .is_some()
                {
                    return None;
                }
                let local = holders.local_used.entry(reach.place).or_default();
                *local = local.checked_add(claim.local_pm)?;
                for cell in &claim.cells {
                    if holders.cells.insert(*cell, holder).is_some() {
                        return None;
                    }
                }
            }
        }
    }
    Some(holders)
}

impl OreHolders {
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
                let Some(claim) = &record.ore_claim else {
                    continue;
                };
                let holder = OreHolder {
                    place: place_index,
                    building: building_index,
                    level: record.number,
                };
                if next
                    .local_by_holder
                    .insert(holder, claim.local_pm)
                    .is_some()
                {
                    return false;
                }
                let used = next.local_used.entry(place_index).or_default();
                let Some(sum) = used.checked_add(claim.local_pm) else {
                    return false;
                };
                *used = sum;
                for cell in &claim.cells {
                    if next.cells.insert(*cell, holder).is_some() {
                        return false;
                    }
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

/// The immutable ore grid shared by places; eligibility excludes all owned and water cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OreGrid {
    /// Width of the row-major map.
    pub width: u32,
    /// Height of the row-major map.
    pub height: u32,
    /// Decoded ore values by map cell.
    pub ore_pm: Vec<u16>,
    /// True only for land outside every place's catchment.
    pub unowned_land: Vec<bool>,
}

/// The immutable ore map and place geometry supplied by the map adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OreReach {
    /// Shared map data, held once rather than copied for every place.
    pub grid: std::sync::Arc<OreGrid>,
    /// This place's position and range.
    pub site: OreSite,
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
        let width = usize::try_from(self.width).ok()?;
        let height = usize::try_from(self.height).ok()?;
        let count = width.checked_mul(height)?;
        if self.ore_pm.len() != count
            || self.unowned_land.len() != count
            || site.x >= self.width
            || site.y >= self.height
            || site.row_scale == 0
        {
            return None;
        }
        let radius = u128::from(site.catchment_metres) + OUTSIDE_LIMIT_METRES;
        let scale = u128::from(site.row_scale) * CELL_METRES;
        let extent = (radius * SCALE).div_ceil(scale);
        let extent = u32::try_from(extent).unwrap_or(u32::MAX);
        let x0 = site.x.saturating_sub(extent);
        let y0 = site.y.saturating_sub(extent);
        let x1 = site.x.saturating_add(extent).min(self.width - 1);
        let y1 = site.y.saturating_add(extent).min(self.height - 1);
        let mut candidates = Vec::new();
        for y in y0..=y1 {
            for x in x0..=x1 {
                let index = usize::try_from(y)
                    .ok()?
                    .checked_mul(width)?
                    .checked_add(usize::try_from(x).ok()?)?;
                let dx = i64::from(x) - i64::from(site.x);
                let dy = i64::from(y) - i64::from(site.y);
                if let Some(cell) = outside_cell(
                    index,
                    dx,
                    dy,
                    site.row_scale,
                    site.catchment_metres,
                    self.ore_pm[index],
                    self.unowned_land[index],
                ) {
                    candidates.push(cell);
                }
            }
        }
        Some(candidates)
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
    let x = u128::from(dx.unsigned_abs()) * CELL_METRES;
    let y = u128::from(dy.unsigned_abs()) * CELL_METRES;
    let squared = x
        .checked_mul(x)?
        .checked_add(y.checked_mul(y)?)?
        .checked_mul(u128::from(row_scale).pow(2))?;
    let radius = u128::from(catchment_metres) + OUTSIDE_LIMIT_METRES;
    if squared > radius.pow(2) * SCALE.pow(2) {
        return None;
    }
    let metres = squared.isqrt() / SCALE;
    let carry_metres = metres.saturating_sub(u128::from(catchment_metres));
    Some(OutsideCell {
        index,
        ore_pm,
        carry_metres: u32::try_from(carry_metres).ok()?,
    })
}

/// Choose the first complete claim; cells held by any level cannot be chosen again.
#[must_use]
pub fn choose_claim(
    local_free_pm: u64,
    candidates: &[OutsideCell],
    held: &BTreeSet<usize>,
) -> Option<OreClaim> {
    let local_pm = local_free_pm.min(CLAIM_PM);
    let mut amount = local_pm;
    let mut free: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|cell| !held.contains(&cell.index))
        .collect();
    free.sort_unstable_by_key(|cell| (cell.carry_metres, Reverse(cell.ore_pm), cell.index));
    let mut cells = Vec::new();
    let mut chosen = BTreeSet::new();
    for cell in free {
        if amount >= CLAIM_PM {
            break;
        }
        if chosen.insert(cell.index) {
            amount += u64::from(cell.ore_pm);
            cells.push(cell);
        }
    }
    if amount < CLAIM_PM {
        return None;
    }
    cells.sort_unstable_by_key(|cell| cell.index);
    Some(OreClaim { local_pm, cells })
}

/// Rebuild the sparse holder map and reject malformed standing and pending ore claims on load.
///
/// # Errors
/// Identifies the place, building and failed ore-claim rule.
pub fn validate_saved_claims(
    rules: &crate::Rules,
    land_by_place: &BTreeMap<String, crate::LandCounts>,
    state: &crate::EconomyState,
) -> Result<OreHolders, String> {
    let mut holders = OreHolders::default();
    for (place_index, place) in state.places.iter().enumerate() {
        let land = land_by_place.get(&place.id);
        let candidates = match land.and_then(|item| item.ore_reach.as_ref()) {
            Some(reach) => reach
                .grid
                .nearby(reach.site)
                .ok_or_else(|| format!("place {}: invalid ore map", place.id))?,
            None => Vec::new(),
        };
        let local_total = land
            .and_then(|item| item.material_pm.get("iron_ore"))
            .copied()
            .unwrap_or(0);
        let holder_place = land
            .and_then(|item| item.ore_reach.as_ref())
            .map_or(place_index, |reach| reach.place);
        for (building_index, building) in place.buildings.iter().enumerate() {
            let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind)
            else {
                continue;
            };
            for record in &building.level_records {
                let name = format!(
                    "place {} building {} level {}",
                    place.id, building.kind, record.number
                );
                let Some(method) = definition.methods.get(record.method as usize) else {
                    continue;
                };
                if method.id != "bog_ore_digging" {
                    if record.ore_claim.is_some() {
                        return Err(format!("{name}: ore claim on another method"));
                    }
                    if record.ore_factor_pm != 1000 {
                        return Err(format!("{name}: non-ore carry factor is not 1000"));
                    }
                    continue;
                }
                let claim = record
                    .ore_claim
                    .as_ref()
                    .ok_or_else(|| format!("{name}: missing ore claim"))?;
                validate_one_claim(claim, &candidates)
                    .map_err(|reason| format!("{name}: {reason}"))?;
                let factor = restore_claim(claim, &candidates)
                    .ok_or_else(|| format!("{name}: invalid ore claim"))?
                    .carry_factor_pm();
                if record.ore_factor_pm != factor {
                    return Err(format!("{name}: ore carry factor does not match claim"));
                }
                if claim
                    .cells
                    .iter()
                    .any(|cell| holders.cells.contains_key(cell))
                {
                    return Err(format!("{name}: outside cell has two holders"));
                }
                let holder = OreHolder {
                    place: holder_place,
                    building: building_index,
                    level: record.number,
                };
                if !holders.reserve(holder, claim, local_total, &candidates) {
                    return Err(format!(
                        "{name}: local ore claims exceed the place's amount"
                    ));
                }
            }
            if let Some(plan) = &building.planned_move {
                let name = format!("place {} building {} pending move", place.id, building.kind);
                let Some(target) = definition.methods.get(plan.target as usize) else {
                    continue;
                };
                if target.id != "bog_ore_digging" {
                    if !plan.ore_claims.is_empty() {
                        return Err(format!("{name}: ore claims on another method"));
                    }
                    continue;
                }
                if plan.ore_claims.len() != plan.grounds.len() {
                    return Err(format!("{name}: claim count does not match destinations"));
                }
                let mut seen = BTreeSet::new();
                for claim in &plan.ore_claims {
                    validate_one_claim(claim, &candidates)
                        .map_err(|reason| format!("{name}: {reason}"))?;
                    if !claim.cells.iter().all(|cell| seen.insert(*cell)) {
                        return Err(format!("{name}: repeated cell in plan"));
                    }
                }
            }
        }
    }
    Ok(holders)
}

fn validate_one_claim(
    claim: &SavedOreClaim,
    candidates: &[OutsideCell],
) -> Result<(), &'static str> {
    if !claim.cells.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err("outside cells are not sorted and unique");
    }
    let mut amount = claim.local_pm;
    for &index in &claim.cells {
        let Some(cell) = candidates
            .iter()
            .find(|cell| u32::try_from(cell.index).ok() == Some(index))
        else {
            return Err("outside cell is not eligible");
        };
        amount = amount
            .checked_add(u64::from(cell.ore_pm))
            .ok_or("ore claim overflows")?;
    }
    if amount < CLAIM_PM {
        return Err("ore claim is short");
    }
    Ok(())
}

/// Plan all destination claims against one snapshot, reserving each choice for later destinations.
#[must_use]
pub fn plan_claims(
    mut local_free_pm: u64,
    candidates: &[OutsideCell],
    held: &BTreeSet<usize>,
    count: usize,
) -> Option<Vec<OreClaim>> {
    let mut used = held.clone();
    let mut result = Vec::with_capacity(count);
    for _ in 0..count {
        let claim = choose_claim(local_free_pm, candidates, &used)?;
        local_free_pm = local_free_pm.checked_sub(claim.local_pm)?;
        used.extend(claim.cells.iter().map(|cell| cell.index));
        result.push(claim);
    }
    Some(result)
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

    /// The exact whole-per-mille weighted carrying factor of this complete claim.
    #[must_use]
    pub fn carry_factor_pm(&self) -> u16 {
        let mut weight = u128::from(self.local_pm) * 1_000;
        let mut amount = u128::from(self.local_pm);
        for cell in &self.cells {
            let value = u128::from(cell.ore_pm);
            let factor = 1_000 * CARRY_HALF_DISTANCE_METRES
                / (CARRY_HALF_DISTANCE_METRES + u64::from(cell.carry_metres));
            weight += value * u128::from(factor);
            amount += value;
        }
        if amount == 0 {
            return 0;
        }
        u16::try_from(weight / amount).unwrap_or(1000)
    }
}

#[cfg(test)]
mod tests;
