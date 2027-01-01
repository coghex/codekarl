//! Grass that nobody has claimed, shared by the day among all the animals that can reach it (CK-880).
//!
//! What a place's levels leave of its own land feeds the animals of that place. Free land beyond it feeds those of every place
//! near enough, and each cell of it once. A day on common ground gives no claim, level or room.

use std::collections::{BTreeMap, BTreeSet};

use ck_sim::exact_ratio::ExactRatio;
use rayon::prelude::*;

use crate::{
    DataError, Date, LandCounts, PlaceState, Rules,
    grazing::{self, Grass, GrazingAccess, Hungry},
    missing_data,
    ore_claims::{OreReach, free_ground::free_land_at},
};

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The fodder reserves of CK-868 D are its first caller."
    )
)]
mod month;

/// The free land of the map that animals can walk to from a place and back in a day, each cell once. It stands as long as the map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commons {
    /// Cells alike in terrain, in the places that reach them and in whose weather they have, added up.
    rows: Vec<Row>,
    /// The row and the fertility of each cell, by its index on the map.
    cells: BTreeMap<u32, (u32, u16)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    terrain: String,
    /// The places that reach it, in the order of their ids.
    places: Vec<String>,
    /// The place whose weather it has: the nearest, or the first by id among equals.
    weather: String,
    fertility_pm: u64,
}

impl Commons {
    /// Find the free land around `sites`, each a place's id and reach. `forage` names the terrain, as its number in the rules, and
    /// the fertility in thousandths of each cell of their map, and nothing for water and ice.
    ///
    /// # Errors
    /// Refuses a place named twice, a cell beyond the map's numbers and a terrain that the rules do not know.
    pub fn new(
        rules: &Rules,
        forage: &[Option<(u16, u16)>],
        sites: &[(&str, &OreReach)],
    ) -> Result<Self, DataError> {
        let refuse = |problem| missing_data("common_grazing.map".into(), problem);
        let mut reached = BTreeMap::<u32, Vec<(u32, &str)>>::new();
        let mut known = BTreeSet::new();
        for (id, reach) in sites {
            if !known.insert(*id) {
                return Err(refuse("a place is named twice"));
            }
            for (cell, metres) in free_land_at(reach, rules.outside_ground.grazing_limit_m) {
                let cell = u32::try_from(cell).map_err(|_| refuse("the map has too many cells"))?;
                reached.entry(cell).or_default().push((metres, id));
            }
        }
        let mut alike = BTreeMap::<(&str, Vec<&str>, &str), Vec<(u32, u16)>>::new();
        for (cell, mut near) in reached {
            let found = forage.get(cell as usize).copied().flatten();
            let Some((terrain, fertility)) = found.filter(|(_, fertility)| *fertility > 0) else {
                continue;
            };
            let terrain = rules
                .terrain_order
                .get(usize::from(terrain))
                .ok_or_else(|| refuse("a terrain is unknown"))?;
            if grazing::suits(rules, terrain) == 0 {
                continue;
            }
            near.sort_unstable();
            let weather = near[0].1;
            let mut places = near.into_iter().map(|(_, id)| id).collect::<Vec<_>>();
            places.sort_unstable();
            let row = alike.entry((terrain, places, weather)).or_default();
            row.push((cell, fertility));
        }
        let mut commons = Self::default();
        for (number, ((terrain, places, weather), found)) in (0..).zip(alike) {
            commons.rows.push(Row {
                terrain: terrain.to_owned(),
                places: places.into_iter().map(str::to_owned).collect(),
                weather: weather.to_owned(),
                fertility_pm: found.iter().map(|(_, pm)| u64::from(*pm)).sum(),
            });
            let found = found.into_iter().map(|(cell, pm)| (cell, (number, pm)));
            commons.cells.extend(found);
        }
        Ok(commons)
    }

    /// The fertility of each row that no level holds and no pending move has set aside.
    fn free(&self, places: &[PlaceState]) -> Result<Vec<u64>, DataError> {
        let mut free = self
            .rows
            .iter()
            .map(|row| row.fertility_pm)
            .collect::<Vec<_>>();
        if self.rows.is_empty() {
            return Ok(free);
        }
        let buildings = places.iter().flat_map(|place| &place.buildings);
        let claims = buildings.flat_map(|building| {
            let standing = building.level_records.iter();
            let pending = building.planned_move.iter().flat_map(|planned| {
                let feeders = planned.feeders.iter().flat_map(|levels| &levels.ore_claims);
                planned.ore_claims.iter().chain(feeders)
            });
            standing
                .filter_map(|record| record.ore_claim.as_ref())
                .chain(pending)
        });
        let held = claims.flat_map(|claim| claim.cells.iter().copied());
        for cell in held.collect::<BTreeSet<_>>() {
            if let Some(&(row, pm)) = self.cells.get(&cell) {
                let row = &mut free[row as usize];
                *row = row.checked_sub(pm.into()).ok_or_else(|| {
                    missing_data("common_grazing.free".into(), "more is held than there is")
                })?;
            }
        }
        Ok(free)
    }
}

/// Common ground of one day, in the units of [`grazing::Pasture`].
#[derive(Clone, Debug)]
struct Pool {
    terrain: String,
    /// The places whose animals reach it, as their order in the economy.
    places: Vec<usize>,
    /// Their ids in order, and the place whose weather it has, which settle the order among equals.
    names: Vec<String>,
    weather: String,
    area: u128,
}

/// All common ground of a day, in the order in which it is shared out: first what the fewest places reach, then what the fewest
/// species eat.
fn pools(
    rules: &Rules,
    places: &[PlaceState],
    lands: &BTreeMap<String, LandCounts>,
    month: u8,
    access: &GrazingAccess,
    wanted: impl Fn(usize) -> bool,
) -> Result<Vec<Pool>, DataError> {
    let overflow = || missing_data("common_grazing.area".into(), "ground overflow");
    let season = u128::from(grazing::season_pm(rules, month)?);
    let mut pools = Vec::new();
    let mut commons = None;
    for (index, place) in places.iter().enumerate() {
        let Some(land) = lands.get(&place.id) else {
            continue;
        };
        commons = commons.or(land.commons.as_ref());
        if !wanted(index) {
            continue;
        }
        let used = crate::ground_capacity::ground_use(rules, place)?;
        for (terrain, &cells) in &land.land_cells {
            let fertility = land.fertility_pm.get(terrain).copied().unwrap_or(0);
            if cells == 0 || fertility == 0 || grazing::suits(rules, terrain) == 0 {
                continue;
            }
            let claims = crate::land_claims::TerrainClaims {
                cells: cells.into(),
                fertility,
                used_fertility: used.fertility.get(terrain).copied().unwrap_or(0),
                extraction_cells: used.cells.get(terrain).copied().unwrap_or(0),
            };
            let open = season * u128::from(access.open_pm(&place.id, terrain));
            let area = claims.unclaimed().checked_mul(open).ok_or_else(overflow)?;
            pools.push(Pool {
                terrain: terrain.clone(),
                places: vec![index],
                names: vec![place.id.clone()],
                weather: place.id.clone(),
                area: area / u128::from(cells),
            });
        }
    }
    if let Some(commons) = commons {
        let order = places.iter().enumerate();
        let order = order
            .map(|(index, place)| (&*place.id, index))
            .collect::<BTreeMap<_, _>>();
        for (row, free) in commons.rows.iter().zip(commons.free(places)?) {
            let near = row.places.iter().filter_map(|id| order.get(&**id).copied());
            let near = near.collect::<Vec<_>>();
            if near.iter().any(|&index| wanted(index)) {
                let open = season * u128::from(access.open_pm(&row.weather, &row.terrain));
                pools.push(Pool {
                    terrain: row.terrain.clone(),
                    names: near.iter().map(|&index| places[index].id.clone()).collect(),
                    places: near,
                    weather: row.weather.clone(),
                    area: u128::from(free).checked_mul(open).ok_or_else(overflow)?,
                });
            }
        }
    }
    pools.retain(|pool| pool.area > 0);
    pools.sort_by_cached_key(|pool| {
        (
            pool.places.len(),
            grazing::suits(rules, &pool.terrain),
            pool.terrain.clone(),
            pool.names.clone(),
            pool.weather.clone(),
        )
    });
    Ok(pools)
}

/// Part of a pool given to one group: the group's order among its place's, and the area.
type Award = ((usize, usize), u128);

/// The two turns in which all pools are shared out: first among the animals in harness, and then among the others (CK-882).
const TURNS: [bool; 2] = [true, false];

/// Share what is `left` of a pool among the groups of its places that have this turn, by the area that each still lacks, and take it
/// off what they lack. What is left over in the sharing goes by the largest remainder, then in the order of place, building, owner, lot,
/// vehicle and species.
fn share_out(
    rules: &Rules,
    pool: &Pool,
    left: &mut u128,
    first: bool,
    groups: &mut [Vec<Hungry<'_>>],
) -> Result<Vec<Award>, DataError> {
    let overflow = || missing_data("common_grazing.share".into(), "shared ground overflow");
    let mut asked = Vec::new();
    let mut total = 0_u128;
    for &place in &pool.places {
        for (number, group) in groups[place].iter().enumerate() {
            if group.first != first || group.unfed.is_zero() {
                continue;
            }
            let Some(need) = group.need(rules, &pool.terrain) else {
                continue;
            };
            let area = u128::try_from((&group.unfed * &need).ceil().to_integer())
                .map_err(|_| overflow())?;
            total = total.checked_add(area).ok_or_else(overflow)?;
            asked.push(((place, number), area, need));
        }
    }
    let area = *left;
    if total <= area {
        *left -= total;
        for &((place, number), ..) in &asked {
            let group = &mut groups[place][number];
            group.found += std::mem::take(&mut group.unfed);
        }
        return Ok(asked
            .into_iter()
            .map(|(group, area, _)| (group, area))
            .collect());
    }
    let mut awards = Vec::with_capacity(asked.len());
    for (group, wanted, need) in asked {
        let scaled = area.checked_mul(wanted).ok_or_else(overflow)?;
        *left -= scaled / total;
        awards.push((group, scaled / total, need, scaled % total));
    }
    let mut order = (0..awards.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| std::cmp::Reverse(awards[index].3));
    for index in order {
        if *left == 0 {
            break;
        }
        awards[index].1 += 1;
        *left -= 1;
    }
    Ok(awards
        .into_iter()
        .map(|((place, number), area, need, _)| {
            let group = &mut groups[place][number];
            let fed = (ExactRatio::from_unsigned(area, 1) / need).min(group.unfed.clone());
            group.unfed -= &fed;
            group.found += fed;
            ((place, number), area)
        })
        .collect())
}

/// Give out a day's grass at all places: to each its own ground, and then the common ground among those that still lack some.
///
/// # Errors
/// Returns an error for levels, species or owners that do not fit the rules.
pub(crate) fn allot(
    rules: &Rules,
    places: &[PlaceState],
    lands: &BTreeMap<String, LandCounts>,
    date: Date,
    access: &GrazingAccess,
) -> Result<Vec<Grass>, DataError> {
    let mut grass = places
        .par_iter()
        .map(|place| grazing::allot(rules, place, date, access))
        .collect::<Vec<_>>()
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut groups = hungry(rules, places, &grass)?;
    if groups.iter().all(Vec::is_empty) {
        return Ok(grass);
    }
    let lacks = groups
        .iter()
        .map(|groups| !groups.is_empty())
        .collect::<Vec<_>>();
    let wanted = |place: usize| lacks[place];
    let pools = pools(rules, places, lands, date.month, access, wanted)?;
    let mut left = pools.iter().map(|pool| pool.area).collect::<Vec<_>>();
    for first in TURNS {
        if groups.iter().flatten().any(|group| group.first == first) {
            for (pool, left) in pools.iter().zip(&mut left) {
                share_out(rules, pool, left, first, &mut groups)?;
            }
        }
    }
    for (grass, groups) in grass.iter_mut().zip(&groups) {
        grass.add_common(groups);
    }
    Ok(grass)
}

fn hungry<'a>(
    rules: &'a Rules,
    places: &[PlaceState],
    grass: &[Grass],
) -> Result<Vec<Vec<Hungry<'a>>>, DataError> {
    let places = places.iter().zip(grass);
    places
        .map(|(place, grass)| grass.hungry(rules, place))
        .collect()
}

/// What each building's animals may find on common ground on a day of each month in the year before the start, by building and
/// species. It was shared once among all places by what their opening herds lack in that month, and nobody takes over what
/// another leaves.
pub(crate) type Year = Vec<Vec<Vec<ExactRatio>>>;

/// Share the common ground of each month of the year before `start` among the places as the opening has them.
///
/// # Errors
/// Returns an error for levels, species or owners that do not fit the rules.
pub(crate) fn year_before(
    rules: &Rules,
    places: &[PlaceState],
    lands: &BTreeMap<String, LandCounts>,
    start: Date,
) -> Result<Vec<Year>, DataError> {
    let mut years = vec![Year::new(); places.len()];
    for month in 1..=12 {
        let day = Date {
            month,
            day: 1,
            ..start
        };
        let grass = allot(rules, places, lands, day, GrazingAccess::all_open())?;
        for (year, grass) in years.iter_mut().zip(grass) {
            year.push(grass.into_common());
        }
    }
    Ok(years)
}

#[cfg(test)]
#[path = "common_grazing_tests.rs"]
mod tests;
