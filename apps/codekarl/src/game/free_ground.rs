//! The pieces of land a place may cut forest and bog on beyond its own (CK-734).

use std::collections::{BTreeSet, VecDeque};

use ck_economy::ore_claims::free_ground::{CutGround, CutMap};
use ck_map::{LandAccess, LandAccessQuality, Scenario, Surface};

/// The map's forest and bog and its pieces of land, worked once for all places.
pub(super) fn cut_map(scenario: &Scenario, terrain_order: &[String]) -> Result<CutMap, String> {
    let data = &scenario.map.data;
    let kinds: Vec<_> = terrain_order
        .iter()
        .map(|name| CutGround::named(name))
        .collect();
    Ok(CutMap {
        ground: data
            .cells
            .iter()
            .map(|cell| match cell {
                Surface::Land { terrain, .. } => {
                    kinds.get(usize::from(*terrain)).copied().flatten()
                }
                _ => None,
            })
            .collect(),
        pieces: land_pieces(
            &data.cells,
            usize::try_from(data.crop.width).map_err(|_| "map width overflow")?,
        )?,
    })
}

/// The number of each cell's piece of land, from 1: cells that are neither sea nor lake, joined to their eight neighbours.
/// Water is 0.
fn land_pieces(cells: &[Surface], width: usize) -> Result<Vec<u32>, String> {
    if width == 0 || !cells.len().is_multiple_of(width) {
        return Err("map cells do not fill its rows".into());
    }
    let height = cells.len() / width;
    let mut pieces = vec![0_u32; cells.len()];
    let mut last = 0_u32;
    let mut queue = VecDeque::new();
    for start in 0..cells.len() {
        if pieces[start] != 0 || !matches!(cells[start], Surface::Land { .. }) {
            continue;
        }
        last = last.checked_add(1).ok_or("too many pieces of land")?;
        pieces[start] = last;
        queue.push_back(start);
        while let Some(at) = queue.pop_front() {
            let (x, y) = (at % width, at / width);
            for next_y in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for next_x in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let next = next_y * width + next_x;
                    if pieces[next] == 0 && matches!(cells[next], Surface::Land { .. }) {
                        pieces[next] = last;
                        queue.push_back(next);
                    }
                }
            }
        }
    }
    Ok(pieces)
}

/// The piece of land each place stands on, in the order of the locations; none for a place whose cell is no land.
pub(super) fn home_pieces(scenario: &Scenario, pieces: &[u32]) -> Vec<Option<u32>> {
    let crop = scenario.map.data.crop;
    let (width, height) = (i64::from(crop.width), i64::from(crop.height));
    scenario
        .locations
        .iter()
        .map(|location| {
            let x = i64::from(location.cell.x) - i64::from(crop.origin.x);
            let y = i64::from(location.cell.y) - i64::from(crop.origin.y);
            if !(0..width).contains(&x) || !(0..height).contains(&y) {
                return None;
            }
            let piece = *pieces.get(usize::try_from(y * width + x).ok()?)?;
            (piece != 0).then_some(piece)
        })
        .collect()
}

/// How a place stands to the land that its people cut on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Standing {
    /// On the mainland, or offshore at high tide only: reached on foot.
    Mainland,
    /// Offshore at all tides, on one piece of land with a mainland place: the map's cells are too coarse to show the strait
    /// between them, and all its ground lies across the water.
    Joined,
    /// Offshore at all tides, on a piece of land without a mainland place.
    Apart,
}

impl Standing {
    /// The piece of land the place's people cut on without a boat.
    pub(super) fn on_foot(self, home: Option<u32>) -> Option<u32> {
        home.filter(|_| self != Self::Joined)
    }
}

/// How each place stands, in the order of the locations.
pub(super) fn standings(scenario: &Scenario, home: &[Option<u32>]) -> Vec<Standing> {
    let access = scenario
        .network
        .as_ref()
        .map_or(&[][..], |network| &network.access);
    let ids: Vec<_> = scenario
        .locations
        .iter()
        .map(|location| location.id.as_str())
        .collect();
    standings_of(home, &ids, access)
}

fn standings_of(home: &[Option<u32>], ids: &[&str], access: &[LandAccess]) -> Vec<Standing> {
    let offshore: BTreeSet<&str> = access
        .iter()
        .filter(|access| access.quality == LandAccessQuality::Offshore)
        .map(|access| access.place.as_str())
        .collect();
    let mainland: BTreeSet<u32> = home
        .iter()
        .zip(ids)
        .filter(|(_, id)| !offshore.contains(*id))
        .filter_map(|(piece, _)| *piece)
        .collect();
    home.iter()
        .zip(ids)
        .map(|(piece, id)| {
            if !offshore.contains(id) {
                Standing::Mainland
            } else if piece.is_some_and(|piece| mainland.contains(&piece)) {
                Standing::Joined
            } else {
                Standing::Apart
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
