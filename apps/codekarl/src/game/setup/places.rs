//! Scenario place names, reach radii and land/sea neighbour queries.

use std::collections::{BTreeMap, VecDeque};

use ck_economy::Rules;

/// The display names of the scenario's places by id, which the character log lines show for a place.
pub(crate) fn place_names(scenario: &ck_map::Scenario) -> BTreeMap<String, String> {
    scenario
        .locations
        .iter()
        .map(|location| (location.id.clone(), location.name.clone()))
        .collect()
}

/// The English-first name of each of the scenario's places by id: its English name when it has one, else its local name (CK-423). The
/// character views carry the role lines and passion names built with these beside the ones built with [`place_names`], and the UI
/// calls pick between them by the player's choice.
pub(crate) fn english_place_names(scenario: &ck_map::Scenario) -> BTreeMap<String, String> {
    scenario
        .locations
        .iter()
        .map(|location| {
            (
                location.id.clone(),
                location
                    .name_en
                    .clone()
                    .unwrap_or_else(|| location.name.clone()),
            )
        })
        .collect()
}

pub(crate) fn nearby_places(
    scenario: &ck_map::Scenario,
    max_range_m: u32,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let locations = scenario
        .locations
        .iter()
        .map(|location| (location.id.clone(), location.cell))
        .collect::<Vec<_>>();
    nearby_places_for_locations(&locations, max_range_m)
}

/// The other places within `limit_m` of each place, the limit included, nearest first and ties in scenario order: the great-circle
/// distance on the ground in whole metres between authored positions, as in [`marriage_reach`].
pub(super) fn sea_neighbours(
    scenario: &ck_map::Scenario,
    limit_m: u32,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let locations = scenario
        .locations
        .iter()
        .map(|p| (p.id.clone(), p.position))
        .collect::<Vec<_>>();
    sea_neighbours_for_positions(&locations, limit_m)
}

pub(super) fn sea_neighbours_for_positions(
    locations: &[(String, ck_map::FixedPoint)],
    limit_m: u32,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let mut result = BTreeMap::new();
    for (index, (id, point)) in locations.iter().enumerate() {
        let mut neighbours = Vec::new();
        for (other_index, (other_id, other)) in locations.iter().enumerate() {
            if index == other_index {
                continue;
            }
            if let Some(metres) = ck_map::great_circle_metres(*point, *other)
                && metres <= u64::from(limit_m)
            {
                neighbours.push((metres, other_index, other_id.clone()));
            }
        }
        neighbours.sort_by_key(|(distance, index, _)| (*distance, *index));
        result.insert(
            id.clone(),
            neighbours
                .into_iter()
                .map(|(metres, _, id)| ck_economy::NearbyPlace {
                    id,
                    distance_m: u32::try_from(metres)
                        .expect("distance is within the u32 metre limit"),
                })
                .collect(),
        );
    }
    result
}

pub(crate) fn max_recruit_range_m(rules: &Rules) -> u32 {
    rules
        .buildings
        .iter()
        .filter_map(|building| building.recruit_range_m)
        // Contract matching and range breaks use the same ground-distance table.
        // Keep enough neighbours even when a contract reaches beyond any job.
        .chain(rules.contract_kinds.iter().filter_map(|kind| {
            kind.range_m
                .map(|range| u32::try_from(range).unwrap_or(u32::MAX))
        }))
        .max()
        .unwrap_or(0)
}

/// The places within `reach_m` of each place, nearest first, by the great-circle distance in whole metres between their authored
/// anchors (CK-366: the marriage pool's reach). The economy's recruitment table is a separate, approximate contract
/// ([`nearby_places`]) and is not used for this.
pub(crate) fn marriage_reach(
    scenario: &ck_map::Scenario,
    reach_m: u64,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let mut result = BTreeMap::new();
    for (source_index, source) in scenario.locations.iter().enumerate() {
        let mut places = scenario
            .locations
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != source_index)
            .filter_map(|(index, place)| {
                let metres = ck_map::great_circle_metres(source.position, place.position)?;
                (metres <= reach_m).then_some((metres, index, place.id.clone()))
            })
            .collect::<Vec<_>>();
        places.sort_by_key(|(metres, index, _)| (*metres, *index));
        result.insert(
            source.id.clone(),
            places
                .into_iter()
                .filter_map(|(metres, _, id)| {
                    Some(ck_economy::NearbyPlace {
                        id,
                        distance_m: u32::try_from(metres).ok()?,
                    })
                })
                .collect(),
        );
    }
    result
}

/// The visiting radius the neighbour table reads: the rules' (`expedition.visit_radius_m`), or its default where a scenario has no
/// economy rules.
pub(crate) fn visit_radius_m(rules: Option<&Rules>) -> u64 {
    rules.map_or_else(
        || ck_economy::ExpeditionRules::default().visit_radius_m,
        |rules| rules.expedition.visit_radius_m,
    )
}

/// Neighbours trade directly (CK-492, the owner's r204): two places are neighbours when their rounded ground distance is under 4 km,
/// they are joined by land within their two visiting radii (`visit_radius_m`; see [`land_joins`]) and neither is an island place, one
/// the network gives an access entry because it is reached only by water. The table is worked once from the map, the network and the
/// places; the relation is symmetric and not passed on.
pub(crate) fn trade_neighbours(
    scenario: &ck_map::Scenario,
    visit_radius_m: u64,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let mut table = marriage_reach(scenario, 3_999);
    let islands: std::collections::BTreeSet<&str> = scenario
        .network
        .as_ref()
        .map(|network| network.access.iter().map(|a| a.place.as_str()).collect())
        .unwrap_or_default();
    let places: BTreeMap<&str, &ck_map::Location> = scenario
        .locations
        .iter()
        .map(|place| (place.id.as_str(), place))
        .collect();
    let map = &scenario.map.data;
    let is_land = |cell: ck_map::Cell| {
        map.crop.contains(cell) && {
            let column = i64::from(cell.x) - i64::from(map.crop.origin.x);
            let row = i64::from(cell.y) - i64::from(map.crop.origin.y);
            usize::try_from(row * i64::from(map.crop.width) + column)
                .ok()
                .and_then(|index| map.cells.get(index))
                .is_some_and(|surface| matches!(surface, ck_map::Surface::Land { .. }))
        }
    };
    for (id, adjacent) in &mut table {
        adjacent.retain(|other| {
            let (Some(first), Some(second)) =
                (places.get(id.as_str()), places.get(other.id.as_str()))
            else {
                return false;
            };
            !islands.contains(id.as_str())
                && !islands.contains(other.id.as_str())
                && land_joins(
                    (first.cell, first.position),
                    (second.cell, second.position),
                    visit_radius_m,
                    is_land,
                )
        });
    }
    table
}

/// Whether a chain of land cells joins two places inside their two visiting radii (CK-492 rule 1): cells that are not sea or lake, each
/// sharing a side with the next (a corner does not join), from the cell holding one place's centre to the cell holding the other's,
/// every cell with its centre within `radius_m` of one place's authored point or the other's. A river is not water here.
pub(super) fn land_joins(
    first: (ck_map::Cell, ck_map::FixedPoint),
    second: (ck_map::Cell, ck_map::FixedPoint),
    radius_m: u64,
    is_land: impl Fn(ck_map::Cell) -> bool,
) -> bool {
    let half = ck_map::FIXED_PER_CELL / 2;
    let centre = |cell: ck_map::Cell| {
        Some(ck_map::FixedPoint {
            x: i32::try_from(i64::from(cell.x) * ck_map::FIXED_PER_CELL + half).ok()?,
            y: i32::try_from(i64::from(cell.y) * ck_map::FIXED_PER_CELL + half).ok()?,
        })
    };
    let usable = |cell: ck_map::Cell| {
        is_land(cell)
            && centre(cell).is_some_and(|point| {
                [first.1, second.1].into_iter().any(|place| {
                    ck_map::great_circle_metres(point, place).is_some_and(|m| m <= radius_m)
                })
            })
    };
    if !usable(first.0) || !usable(second.0) {
        return false;
    }
    let mut seen = std::collections::BTreeSet::from([first.0]);
    let mut queue = VecDeque::from([first.0]);
    while let Some(cell) = queue.pop_front() {
        if cell == second.0 {
            return true;
        }
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let next = ck_map::Cell {
                x: cell.x + dx,
                y: cell.y + dy,
            };
            if usable(next) && seen.insert(next) {
                queue.push_back(next);
            }
        }
    }
    false
}

pub(super) fn nearby_places_for_locations(
    locations: &[(String, ck_map::Cell)],
    max_range_m: u32,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let mut result = BTreeMap::new();
    for (source_index, (source_id, source_cell)) in locations.iter().enumerate() {
        let mut destinations = locations
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != source_index)
            .filter_map(|(index, (destination_id, destination_cell))| {
                let distance_m = ground_distance_m(*source_cell, *destination_cell)?;
                (distance_m <= u64::from(max_range_m)).then_some((
                    distance_m,
                    index,
                    destination_id.clone(),
                ))
            })
            .collect::<Vec<_>>();
        destinations.sort_by_key(|(distance_m, index, _)| (*distance_m, *index));
        result.insert(
            source_id.clone(),
            destinations
                .into_iter()
                .map(|(distance_m, _, id)| ck_economy::NearbyPlace {
                    id,
                    distance_m: u32::try_from(distance_m)
                        .expect("distance is bounded by the u32 maximum range"),
                })
                .collect(),
        );
    }
    result
}

pub(crate) fn ground_distance_m(first: ck_map::Cell, second: ck_map::Cell) -> Option<u64> {
    let dx = i64::from(first.x) - i64::from(second.x);
    let dy = i64::from(first.y) - i64::from(second.y);
    let squared = u128::try_from(
        i128::from(dx)
            .checked_mul(i128::from(dx))?
            .checked_add(i128::from(dy).checked_mul(i128::from(dy))?)?,
    )
    .ok()?;
    let cell_distance = u64::try_from(squared.isqrt()).ok()?;
    let midpoint_row = (i64::from(first.y) + i64::from(second.y)).div_euclid(2);
    let scale = u64::from(ck_map::ground_scale_for_row(midpoint_row));
    cell_distance
        .checked_mul(839)?
        .checked_mul(scale)
        .map(|scaled| scaled / 65_536)
}
