//! What islanders reach by boat to cut forest and bog, worked once from the map and its network (CK-740).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;

use ck_economy::ore_claims::across_water::{
    AcrossWater, ByGround, CellAcross, ClassAcross, Crossing,
};
use ck_economy::ore_claims::free_ground::{CutGround, OutsideReach};
use ck_economy::ore_claims::{OreHolders, OreReach, OreSite, OutsideCell};
use ck_economy::{LandCounts, Rules};
use ck_map::{LandNetwork, Scenario, Surface};

use super::free_ground::{Standing, home_pieces, standings};

const GROUNDS: [CutGround; 2] = [CutGround::Forest, CutGround::Bog];

/// Give each island place what each class of boat reaches from it.
pub(super) fn add_ground_across(
    scenario: &Scenario,
    rules: &Rules,
    counts: &mut [LandCounts],
) -> Result<(), String> {
    let reaches = ByGround {
        forest: rules.outside_ground.forest,
        bog: rules.outside_ground.bog,
    };
    let Some(network) = scenario
        .network
        .as_ref()
        .filter(|_| GROUNDS.iter().any(|ground| reaches.of(*ground).is_some()))
    else {
        return Ok(());
    };
    let Some(grid) = counts
        .iter()
        .find_map(|count| count.ore_reach.as_ref())
        .map(|reach| Arc::clone(&reach.grid))
    else {
        return Ok(());
    };
    let home = home_pieces(scenario, &grid.cut.pieces);
    let standings = standings(scenario, &home);
    let data = &scenario.map.data;
    let map = BoatMap {
        cells: &data.cells,
        width: usize::try_from(data.crop.width).map_err(|_| "map width overflow")?,
        owners: &scenario.catchment_owners,
        glacier: &data.glacier,
        first_row: i64::from(data.crop.origin.y),
        scale: &ck_map::ground_scale_for_row,
        limit_m: u64::from(rules.outside_ground.water_limit_m),
        reaches,
    };
    for (index, count) in counts.iter_mut().enumerate() {
        let Some(place) = count
            .ore_reach
            .as_mut()
            .filter(|_| standings[index] != Standing::Mainland)
        else {
            continue;
        };
        let island = Island {
            place,
            home: home[index],
            id: &scenario.locations[index].id,
        };
        let across = if standings[index] == Standing::Joined {
            joined(&map, network, rules, &island)
        } else {
            apart(&map, network, rules, &island)
        };
        place.across = Some(Arc::new(across));
    }
    Ok(())
}

/// The map as the boats see it.
struct BoatMap<'a> {
    cells: &'a [Surface],
    width: usize,
    owners: &'a [Option<usize>],
    glacier: &'a [bool],
    /// The world's row of the map's first.
    first_row: i64,
    /// The ground scale of a row of the world.
    scale: &'a dyn Fn(i64) -> u32,
    /// The farthest way over water, in metres.
    limit_m: u64,
    reaches: ByGround<Option<OutsideReach>>,
}

struct Island<'a> {
    place: &'a OreReach,
    /// The piece of land it stands on.
    home: Option<u32>,
    id: &'a str,
}

/// Metres over water: at sea and on a lake.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Water {
    sea: u64,
    lake: u64,
}

impl Water {
    fn metres(self) -> u64 {
        self.sea + self.lake
    }
}

impl BoatMap<'_> {
    fn row_scale(&self, cell: usize) -> u32 {
        let row = i64::try_from(cell / self.width).unwrap_or(i64::MAX);
        (self.scale)(self.first_row.saturating_add(row))
    }

    /// The metres of a step from one cell to one that touches it, by the ground scale of the row it leaves.
    fn step(&self, from: usize, to: usize) -> u64 {
        let scale = 839 * u64::from(self.row_scale(from));
        if from % self.width == to % self.width || from / self.width == to / self.width {
            scale / 65_536
        } else {
            scale * 1_414 / 65_536_000
        }
    }

    /// The shortest way over water to every cell within the limit from any of `starts`, by the steps that `moves` allows.
    /// Where two neighbours give the same metres the way comes from the one of the lower index, whatever was visited first.
    fn ways(
        &self,
        starts: &[usize],
        moves: impl Fn(usize) -> Vec<usize>,
    ) -> BTreeMap<usize, Water> {
        struct Way {
            water: Water,
            from: Option<usize>,
        }
        let mut found = BTreeMap::<usize, Way>::new();
        let mut done = BTreeSet::new();
        let mut next = BinaryHeap::new();
        for &start in starts {
            found.insert(
                start,
                Way {
                    water: Water::default(),
                    from: None,
                },
            );
            next.push(Reverse((0, start)));
        }
        while let Some(Reverse((_, at))) = next.pop() {
            if !done.insert(at) {
                continue;
            }
            let here = found[&at].water;
            for to in moves(at) {
                let step = self.step(at, to);
                let mut water = here;
                match self.cells[to] {
                    Surface::Lake => water.lake += step,
                    _ => water.sea += step,
                }
                let metres = water.metres();
                let better = found.get(&to).is_none_or(|known| {
                    metres < known.water.metres()
                        || metres == known.water.metres()
                            && known.from.is_some_and(|from| at < from)
                });
                if metres <= self.limit_m && better {
                    found.insert(
                        to,
                        Way {
                            water,
                            from: Some(at),
                        },
                    );
                    next.push(Reverse((metres, to)));
                }
            }
        }
        found
            .into_iter()
            .map(|(cell, way)| (cell, way.water))
            .collect()
    }

    /// The land beside the water reached, but for the island's own piece, each cell with the way to its nearest neighbour there.
    fn shores(
        &self,
        ways: &BTreeMap<usize, Water>,
        pieces: &[u32],
        home: Option<u32>,
    ) -> BTreeMap<usize, Water> {
        let mut shores = BTreeMap::<usize, Water>::new();
        // The cells come by their index, so the first of two equal neighbours is the lower.
        for (&cell, &water) in ways {
            for beside in self.beside(cell) {
                if matches!(self.cells[beside], Surface::Land { .. })
                    && Some(pieces[beside]) != home
                    && shores
                        .get(&beside)
                        .is_none_or(|known| water.metres() < known.metres())
                {
                    shores.insert(beside, water);
                }
            }
        }
        shores
    }

    /// The cells that share an edge with this one.
    fn beside(&self, cell: usize) -> impl Iterator<Item = usize> {
        let x = cell % self.width;
        [
            cell.checked_sub(self.width),
            (x > 0).then(|| cell - 1),
            (x + 1 < self.width).then(|| cell + 1),
            Some(cell + self.width).filter(|below| *below < self.cells.len()),
        ]
        .into_iter()
        .flatten()
    }

    /// The pieces of land on which a place owns ground of a kind, with the cells of each.
    fn own_pieces(&self, place: &OreReach, ground: CutGround) -> BTreeMap<u32, usize> {
        let mut own = BTreeMap::new();
        for (cell, owner) in self.owners.iter().enumerate() {
            if *owner == Some(place.place)
                && !self.glacier[cell]
                && place.grid.cut.ground[cell] == Some(ground)
            {
                *own.entry(place.grid.cut.pieces[cell]).or_default() += 1;
            }
        }
        own
    }
}

/// The free ground around a cell of land that stands for a place, on that cell's piece of land.
fn around(place: &OreReach, site: OreSite, piece: Option<u32>) -> OreReach {
    OreReach {
        grid: Arc::clone(&place.grid),
        site,
        piece,
        across: None,
        place: place.place,
        holders: Arc::new(OreHolders::default()),
    }
}

/// The open cells of a node's landings that a class of boat may use there.
fn landing_cells(network: &LandNetwork, map: &BoatMap, node: u64, class: usize) -> Vec<usize> {
    network
        .landings
        .iter()
        .filter(|landing| landing.node == node)
        .filter(|landing| landing.bodies.get(class).is_some_and(|body| *body >= 0))
        .filter_map(|landing| landing.cell)
        .filter_map(|cell| index_of(cell, map.width))
        .collect()
}

fn index_of([x, y]: [i32; 2], width: usize) -> Option<usize> {
    let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
    (x < width).then(|| y * width + x)
}

/// The steps of a class of boat over the network's water.
fn moves(network: &LandNetwork, width: usize, class: usize) -> impl Fn(usize) -> Vec<usize> + '_ {
    move |cell| {
        let at = [cell % width, cell / width].map(|at| i32::try_from(at).unwrap_or(i32::MAX));
        network
            .water()
            .moves(class, at)
            .into_iter()
            .filter_map(|cell| index_of(cell, width))
            .collect()
    }
}

/// An island place on one piece of land with a mainland place: all it cuts lies beyond its strait.
fn joined(map: &BoatMap, network: &LandNetwork, rules: &Rules, island: &Island) -> AcrossWater {
    let strait = network
        .straits
        .iter()
        .find(|strait| strait.place == island.id);
    let beyond = around(island.place, island.place.site, island.home);
    let free = free_around(map, &beyond);
    let classes = network
        .classes
        .iter()
        .enumerate()
        .map(|(number, class)| {
            let water = match strait {
                Some(strait) => (strait.classes.contains(&class.id)
                    && strait.length_m <= map.limit_m)
                    .then_some(Water {
                        sea: strait.length_m,
                        lake: 0,
                    }),
                None => way_to_landing(map, network, island.id, number),
            };
            let crossing =
                water.and_then(|water| Crossing::over(rules, &class.id, water.sea, water.lake));
            joined_class(&class.id, crossing, &free)
        })
        .collect();
    AcrossWater {
        own: ByGround {
            forest: map.reaches.forest.is_some(),
            bog: map.reaches.bog.is_some(),
        },
        classes,
    }
}

fn joined_class(
    class: &str,
    crossing: Option<Crossing>,
    free: &ByGround<Vec<OutsideCell>>,
) -> ClassAcross {
    let cells = |ground: CutGround| {
        crossing.map_or_else(Vec::new, |crossing| {
            let mut cells: Vec<_> = free
                .of(ground)
                .iter()
                .map(|cell| CellAcross {
                    index: cell.index,
                    land_metres: cell.carry_metres,
                    crossing,
                })
                .collect();
            cells.sort_unstable_by_key(|cell| cell.index);
            cells
        })
    };
    ClassAcross {
        class: class.to_owned(),
        own: ByGround {
            forest: crossing,
            bog: crossing,
        },
        cells: ByGround {
            forest: cells(CutGround::Forest),
            bog: cells(CutGround::Bog),
        },
    }
}

fn free_around(map: &BoatMap, site: &OreReach) -> ByGround<Vec<OutsideCell>> {
    let mut free = ByGround::default();
    for ground in GROUNDS {
        if let Some(reach) = *map.reaches.of(ground) {
            *free.of_mut(ground) = site.free_cells(ground, reach);
        }
    }
    free
}

/// The shortest way from an island place's landings to those of the mainland node it is reached from.
fn way_to_landing(
    map: &BoatMap,
    network: &LandNetwork,
    place: &str,
    class: usize,
) -> Option<Water> {
    let from = network.place_node(place)?.id;
    let to = network
        .access
        .iter()
        .find(|access| access.place == place)?
        .landing;
    let ways = map.ways(
        &landing_cells(network, map, from, class),
        moves(network, map.width, class),
    );
    landing_cells(network, map, to, class)
        .into_iter()
        .filter_map(|cell| Some((ways.get(&cell)?.metres(), cell)))
        .min()
        .map(|(_, cell)| ways[&cell])
}

/// An island place alone on its piece of land: what its boats reach over the water.
fn apart(map: &BoatMap, network: &LandNetwork, rules: &Rules, island: &Island) -> AcrossWater {
    let node = network.place_node(island.id).map(|node| node.id);
    let ways: Vec<_> = network
        .classes
        .iter()
        .enumerate()
        .map(|(number, class)| {
            let starts =
                node.map_or_else(Vec::new, |node| landing_cells(network, map, node, number));
            (
                class.id.as_str(),
                map.ways(&starts, moves(network, map.width, number)),
            )
        })
        .collect();
    apart_by(map, rules, island, &ways)
}

/// As [`apart`], from the ways over water of each class.
fn apart_by(
    map: &BoatMap,
    rules: &Rules,
    island: &Island,
    ways: &[(&str, BTreeMap<usize, Water>)],
) -> AcrossWater {
    let place = island.place;
    let pieces = &place.grid.cut.pieces;
    let own = ByGround {
        forest: map.own_pieces(place, CutGround::Forest),
        bog: map.own_pieces(place, CutGround::Bog),
    };
    let across = |ground: CutGround| {
        let own = own.of(ground);
        let at_home = island
            .home
            .and_then(|home| own.get(&home).copied())
            .unwrap_or(0);
        map.reaches.of(ground).is_some() && own.values().sum::<usize>() - at_home > at_home
    };
    let mut free = BTreeMap::new();
    let classes = ways
        .iter()
        .map(|(class, ways)| {
            let shores = map.shores(ways, pieces, island.home);
            let mut found = ClassAcross {
                class: (*class).to_owned(),
                ..ClassAcross::default()
            };
            let crossing = |water: Water| Crossing::over(rules, class, water.sea, water.lake);
            for ground in GROUNDS {
                *found.own.of_mut(ground) = shores
                    .iter()
                    .filter(|(shore, _)| own.of(ground).contains_key(&pieces[**shore]))
                    .min_by_key(|(shore, water)| (water.metres(), **shore))
                    .and_then(|(_, water)| crossing(*water));
                // For each free cell its best shore: the least way, then the less water, then the lower index.
                let mut best = BTreeMap::<usize, (u64, u64, usize, u32)>::new();
                for (&shore, water) in &shores {
                    let near = free
                        .entry(shore)
                        .or_insert_with(|| free_around(map, &shore_site(map, place, shore)));
                    for cell in near.of(ground) {
                        let land = u64::from(cell.carry_metres);
                        let way = (
                            land + water.metres(),
                            water.metres(),
                            shore,
                            cell.carry_metres,
                        );
                        best.entry(cell.index)
                            .and_modify(|known| *known = way.min(*known))
                            .or_insert(way);
                    }
                }
                *found.cells.of_mut(ground) = best
                    .into_iter()
                    .filter_map(|(index, (_, _, shore, land_metres))| {
                        Some(CellAcross {
                            index,
                            land_metres,
                            crossing: crossing(shores[&shore])?,
                        })
                    })
                    .collect();
            }
            found
        })
        .collect();
    AcrossWater {
        own: ByGround {
            forest: across(CutGround::Forest),
            bog: across(CutGround::Bog),
        },
        classes,
    }
}

fn shore_site(map: &BoatMap, place: &OreReach, shore: usize) -> OreReach {
    let at = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    around(
        place,
        OreSite {
            x: at(shore % map.width),
            y: at(shore / map.width),
            row_scale: map.row_scale(shore),
            catchment_metres: 0,
        },
        Some(place.grid.cut.pieces[shore]),
    )
}

#[cfg(test)]
mod tests;
