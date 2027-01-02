//! Loading M9 economy inputs and adapting map catchments to land and fertility counts.

use std::path::Path;

#[cfg(test)]
use ck_economy::EconomyState;
use ck_economy::{LandCounts, Rules, ScenarioEconomy, StartLocation};
use ck_map::{Scenario, Surface};

/// Count owned land, fertility and sea cells; glaciers and lakes are not land.
pub(crate) fn land_counts(scenario: &Scenario, rules: &Rules) -> Result<Vec<LandCounts>, String> {
    let mut counts = land_counts_on_foot(scenario, &rules.terrain_order)?;
    super::island_boats::add_ground_across(scenario, rules, &mut counts)?;
    add_commons(scenario, rules, &mut counts)?;
    Ok(counts)
}

/// Give all places the free land that their animals graze by day, found once (CK-880). Ice feeds nobody.
fn add_commons(
    scenario: &Scenario,
    rules: &Rules,
    counts: &mut [LandCounts],
) -> Result<(), String> {
    let data = &scenario.map.data;
    let forage = data
        .cells
        .iter()
        .zip(&data.fertility)
        .zip(&data.glacier)
        .map(|((cell, &fertility), &ice)| match cell {
            Surface::Land { terrain, .. } if !ice => Some((*terrain, fertility)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let sites = scenario
        .locations
        .iter()
        .zip(&*counts)
        .filter_map(|(location, count)| Some((location.id.as_str(), count.ore_reach.as_ref()?)))
        .collect::<Vec<_>>();
    let commons = ck_economy::common_grazing::commons_around(rules, &forage, &sites)
        .map_err(|error| error.to_string())?;
    let commons = std::sync::Arc::new(commons);
    for count in counts.iter_mut().filter(|count| count.ore_reach.is_some()) {
        count.commons = Some(std::sync::Arc::clone(&commons));
    }
    Ok(())
}

/// The land of every place, without what islanders reach by boat.
fn land_counts_on_foot(
    scenario: &Scenario,
    terrain_order: &[String],
) -> Result<Vec<LandCounts>, String> {
    let mut counts = land_counts_from_cells(
        &scenario.catchment_owners,
        &scenario.map.data.cells,
        &scenario.map.data.fertility,
        &scenario.map.data.glacier,
        terrain_order,
        scenario.locations.len(),
    )?;
    add_material_counts(
        &scenario.catchment_owners,
        &scenario.map.data.cells,
        &scenario.map.data.glacier,
        &scenario.map.data.materials,
        &mut counts,
    )?;
    add_water_access(scenario, terrain_order, &mut counts)?;
    add_outside_reach(scenario, terrain_order, &mut counts)?;
    Ok(counts)
}

/// Give each place the map beyond its own land: the ore there, and the forest and bog it may cut.
fn add_outside_reach(
    scenario: &Scenario,
    terrain_order: &[String],
    counts: &mut [LandCounts],
) -> Result<(), String> {
    use ck_economy::ore_claims::{OreGrid, OreReach, OreSite};
    use std::sync::Arc;

    let data = &scenario.map.data;
    let ore = data
        .materials
        .get("iron_ore")
        .cloned()
        .unwrap_or_else(|| vec![0; data.cells.len()]);
    if ore.len() != data.cells.len()
        || scenario.catchment_owners.len() != data.cells.len()
        || counts.len() != scenario.locations.len()
    {
        return Err("ore map dimensions do not match scenario".into());
    }
    let cut = super::free_ground::cut_map(scenario, terrain_order)?;
    let home = super::free_ground::home_pieces(scenario, &cut.pieces);
    let standings = super::free_ground::standings(scenario, &home);
    let grid = Arc::new(OreGrid {
        width: data.crop.width,
        height: data.crop.height,
        ore_pm: ore,
        unowned_land: data
            .cells
            .iter()
            .zip(&scenario.catchment_owners)
            .map(|(cell, owner)| owner.is_none() && matches!(cell, Surface::Land { .. }))
            .collect(),
        cut,
    });
    for (index, location) in scenario.locations.iter().enumerate() {
        if location.abandoned {
            continue;
        }
        let kind = &scenario.location_kinds.kinds[location.kind_index];
        let catchment_metres = location
            .catchment_m
            .unwrap_or_else(|| kind.catchment_m[usize::from(location.size - kind.min_size)]);
        let x = u32::try_from(i64::from(location.cell.x) - i64::from(data.crop.origin.x))
            .map_err(|_| format!("{} is outside ore crop", location.id))?;
        let y = u32::try_from(i64::from(location.cell.y) - i64::from(data.crop.origin.y))
            .map_err(|_| format!("{} is outside ore crop", location.id))?;
        if x >= data.crop.width || y >= data.crop.height {
            return Err(format!("{} is outside ore crop", location.id));
        }
        counts[index].ore_reach = Some(OreReach {
            grid: Arc::clone(&grid),
            site: OreSite {
                x,
                y,
                row_scale: ck_map::ground_scale_for_row(i64::from(location.cell.y)),
                catchment_metres,
            },
            piece: standings[index].on_foot(home[index]),
            across: None,
            place: index,
            holders: Arc::new(ck_economy::ore_claims::OreHolders::default()),
        });
    }
    Ok(())
}

fn add_material_counts(
    owners: &[Option<usize>],
    cells: &[Surface],
    glacier: &[bool],
    layers: &std::collections::BTreeMap<String, Vec<u16>>,
    counts: &mut [LandCounts],
) -> Result<(), String> {
    for (name, values) in layers {
        if values.len() != cells.len()
            || owners.len() != cells.len()
            || glacier.len() != cells.len()
        {
            return Err(format!("material {name} grid does not match map cells"));
        }
        for (index, value) in values.iter().enumerate() {
            let Some(owner) = owners[index] else { continue };
            if glacier[index] || !matches!(cells[index], Surface::Land { .. }) {
                continue;
            }
            let count = counts
                .get_mut(owner)
                .ok_or_else(|| format!("unknown location index {owner}"))?;
            let amount = count.material_pm.entry(name.clone()).or_default();
            *amount = amount
                .checked_add(u64::from(*value))
                .ok_or_else(|| format!("material {name} sum overflow"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn material_counts_sum_decoded_owned_land_only() {
    let land = Surface::Land {
        terrain: 0,
        usable: true,
    };
    let owners = [Some(0), Some(0), Some(0), Some(0), Some(0), Some(0)];
    let cells = [land, land, land, land, land, Surface::Lake];
    let layers =
        std::collections::BTreeMap::from([("clay".into(), vec![1000, 1000, 1000, 501, 498, 1000])]);
    let mut counts = vec![LandCounts::default()];
    add_material_counts(&owners, &cells, &[false; 6], &layers, &mut counts).unwrap();
    assert_eq!(counts[0].material_pm["clay"], 3999);
    let mut next = layers;
    next.get_mut("clay").unwrap()[4] = 501;
    let mut counts = vec![LandCounts::default()];
    add_material_counts(&owners, &cells, &[false; 6], &next, &mut counts).unwrap();
    assert_eq!(counts[0].material_pm["clay"], 4002);
}

fn land_counts_from_cells(
    owners: &[Option<usize>],
    cells: &[Surface],
    fertility: &[u16],
    glacier: &[bool],
    terrain_order: &[String],
    location_count: usize,
) -> Result<Vec<LandCounts>, String> {
    let mut counts = vec![LandCounts::default(); location_count];
    if owners.len() != cells.len() || fertility.len() != cells.len() || glacier.len() != cells.len()
    {
        return Err(
            "scenario catchment owner, fertility and glacier grids do not match map cells"
                .to_owned(),
        );
    }
    for (index, (owner, cell)) in owners.iter().zip(cells).enumerate() {
        let Some(owner) = owner else {
            continue;
        };
        if glacier[index] {
            continue;
        }
        let count = counts
            .get_mut(*owner)
            .ok_or_else(|| format!("catchment names unknown location index {owner}"))?;
        match cell {
            Surface::Sea { .. } => {
                count.sea = count
                    .sea
                    .checked_add(1)
                    .ok_or_else(|| "sea cell count overflow".to_owned())?;
            }
            Surface::Land { terrain, .. } => {
                let name = terrain_order.get(usize::from(*terrain)).ok_or_else(|| {
                    format!("terrain style index {terrain} is absent from economy rules")
                })?;
                let cells = count.land_cells.entry(name.clone()).or_default();
                *cells = cells
                    .checked_add(1)
                    .ok_or_else(|| format!("land {name} cell count overflow"))?;
                let total = count.fertility_pm.entry(name.clone()).or_default();
                *total = total
                    .checked_add(u64::from(fertility[index]))
                    .ok_or_else(|| format!("{name} fertility sum overflow"))?;
                if fertility[index] > 0 {
                    count.fertile_cells = count
                        .fertile_cells
                        .checked_add(1)
                        .ok_or_else(|| "fertile cell count overflow".to_owned())?;
                    let usable = count
                        .fertile_cells_by_terrain
                        .entry(name.clone())
                        .or_default();
                    *usable = usable
                        .checked_add(1)
                        .ok_or_else(|| format!("{name} fertile cell count overflow"))?;
                }
            }
            Surface::Lake => {
                count.lake = count
                    .lake
                    .checked_add(1)
                    .ok_or_else(|| "lake cell count overflow".to_owned())?;
            }
        }
    }
    Ok(counts)
}

// The landmass is global, not restricted to a place's catchment. Each component is visited once.
#[expect(
    clippy::too_many_lines,
    reason = "The map pass derives the related water predicates together"
)]
fn add_water_access(
    scenario: &Scenario,
    terrain_order: &[String],
    counts: &mut [LandCounts],
) -> Result<(), String> {
    use ck_map::{Cell, FIXED_PER_CELL};
    use std::collections::VecDeque;
    let data = &scenario.map.data;
    let width = usize::try_from(data.crop.width).map_err(|_| "map width overflow")?;
    let height = usize::try_from(data.crop.height).map_err(|_| "map height overflow")?;
    let index = |x: i64, y: i64| -> Option<usize> {
        let x = usize::try_from(x - i64::from(data.crop.origin.x)).ok()?;
        let y = usize::try_from(y - i64::from(data.crop.origin.y)).ok()?;
        (x < width && y < height).then_some(y * width + x)
    };
    let neighbours = |at: usize| {
        let x = at % width;
        let y = at / width;
        [
            x.checked_sub(1).map(|x| y * width + x),
            (x + 1 < width).then_some(y * width + x + 1),
            y.checked_sub(1).map(|y| y * width + x),
            (y + 1 < height).then_some((y + 1) * width + x),
        ]
    };
    for (i, surface) in data.cells.iter().enumerate() {
        if !matches!(surface, Surface::Sea { .. }) {
            continue;
        }
        let Some(owner) = scenario.catchment_owners[i] else {
            continue;
        };
        let mut shore = false;
        let mut cliff = false;
        for neighbour in neighbours(i).into_iter().flatten() {
            if let Surface::Land { terrain, .. } = data.cells[neighbour] {
                shore = true;
                cliff |= terrain_order
                    .get(usize::from(terrain))
                    .is_some_and(|t| t == "mountain");
            }
        }
        if shore {
            counts[owner].shore = counts[owner].shore.checked_add(1).ok_or("shore overflow")?;
        }
        if cliff {
            counts[owner].cliff = counts[owner].cliff.checked_add(1).ok_or("cliff overflow")?;
        }
    }
    let mut component = vec![usize::MAX; data.cells.len()];
    let mut islands = Vec::new();
    for start in 0..data.cells.len() {
        if component[start] != usize::MAX || !matches!(data.cells[start], Surface::Land { .. }) {
            continue;
        }
        let id = islands.len();
        let mut queue = VecDeque::from([start]);
        component[start] = id;
        let mut size = 0_u64;
        let mut touches_sea = false;
        while let Some(at) = queue.pop_front() {
            size += 1;
            for neighbour in neighbours(at).into_iter().flatten() {
                match data.cells[neighbour] {
                    Surface::Sea { .. } => touches_sea = true,
                    Surface::Land { .. } if component[neighbour] == usize::MAX => {
                        component[neighbour] = id;
                        queue.push_back(neighbour);
                    }
                    _ => {}
                }
            }
        }
        islands.push(size <= 400 && touches_sea);
    }
    for (place, location) in scenario.locations.iter().enumerate() {
        let Cell { x, y } = location.cell;
        if let Some(at) = index(i64::from(x), i64::from(y)) {
            counts[place].marine_island = islands.get(component[at]).copied().unwrap_or(false);
        }
    }
    if let Some(network) = &scenario.map.river_network {
        for stretch in &network.stretches {
            for pair in stretch.points.windows(2) {
                let (x0, y0) = (i64::from(pair[0].x), i64::from(pair[0].y));
                let (x1, y1) = (i64::from(pair[1].x), i64::from(pair[1].y));
                let (dx, dy) = (x1 - x0, y1 - y0);
                let (mut x, mut y) = (x0.div_euclid(FIXED_PER_CELL), y0.div_euclid(FIXED_PER_CELL));
                let (end_x, end_y) = (x1.div_euclid(FIXED_PER_CELL), y1.div_euclid(FIXED_PER_CELL));
                let (sx, sy) = (dx.signum(), dy.signum());
                loop {
                    if let Some(owner) = index(x, y).and_then(|i| scenario.catchment_owners[i]) {
                        counts[owner].river = true;
                    }
                    if x == end_x && y == end_y {
                        break;
                    }
                    let next_x = if sx > 0 {
                        (x + 1) * FIXED_PER_CELL - x0
                    } else {
                        x0 - x * FIXED_PER_CELL
                    };
                    let next_y = if sy > 0 {
                        (y + 1) * FIXED_PER_CELL - y0
                    } else {
                        y0 - y * FIXED_PER_CELL
                    };
                    if x == end_x {
                        y += sy;
                    } else if y == end_y {
                        x += sx;
                    } else {
                        let a = i128::from(next_x) * i128::from(dy.abs());
                        let b = i128::from(next_y) * i128::from(dx.abs());
                        if a <= b {
                            x += sx;
                        }
                        if b <= a {
                            y += sy;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// The shared economy rules of `asset_root`, or `None` for assets that predate M9 (no `game/economy.toml`), which have no
/// economy to show.
pub(crate) fn load_rules(asset_root: &Path) -> Result<Option<Rules>, String> {
    let path = asset_root.join("game/economy.toml");
    if !path.exists() {
        return Ok(None);
    }
    #[cfg_attr(
        not(test),
        expect(
            unused_mut,
            reason = "only the application's own tests change the rules"
        )
    )]
    let mut rules = Rules::load(&path).map_err(|error| error.to_string())?;
    // The shipped rules have trade on, which opens every new game with every trader's first look: minutes of work for a game of the real
    // scenario, and the application's tests start that game by the hundred and run years of it. They run with trade off unless a case
    // turns it on for its own thread (CK-434).
    #[cfg(test)]
    if !TRADE_LOOKS.with(std::cell::Cell::get) {
        rules.expedition.looks = false;
    }
    Ok(Some(rules))
}

#[cfg(test)]
thread_local! {
    /// Whether this test thread's games have the shipped rules' trade on (see [`load_rules`]).
    pub(crate) static TRADE_LOOKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Build the scenario's deterministic opening economy; fixture scenarios that
/// predate M9 deliberately retain the empty state.
#[cfg(test)]
pub(crate) fn starting_economy(
    asset_root: &Path,
    scenario_directory: &Path,
    scenario: &Scenario,
) -> Result<(EconomyState, Vec<String>), String> {
    starting_economy_seeded(asset_root, scenario_directory, scenario, 0)
}

#[cfg(test)]
pub(crate) fn starting_economy_seeded(
    asset_root: &Path,
    scenario_directory: &Path,
    scenario: &Scenario,
    seed: u64,
) -> Result<(EconomyState, Vec<String>), String> {
    let climate = if asset_root.join("game/weather.toml").exists() {
        let rules = load_rules(asset_root)?;
        if let Some(rules) = rules {
            let weather = super::setup::WeatherData::load(asset_root, scenario)?;
            weather.normal_fuel_climate(
                ck_sim::Date {
                    year: scenario.start.year,
                    month: scenario.start.month,
                    day: scenario.start.day,
                    hour: scenario.start.hour,
                },
                rules.fuel_heat_base_tenths,
            )?
        } else {
            std::collections::BTreeMap::new()
        }
    } else {
        std::collections::BTreeMap::new()
    };
    starting_economy_seeded_with_climate(asset_root, scenario_directory, scenario, seed, &climate)
}

#[cfg(test)]
pub(crate) fn starting_economy_seeded_with_climate(
    asset_root: &Path,
    scenario_directory: &Path,
    scenario: &Scenario,
    seed: u64,
    climate: &std::collections::BTreeMap<String, ck_economy::StartFuelClimate>,
) -> Result<(EconomyState, Vec<String>), String> {
    let Some((rules, data, starts)) =
        starting_economy_inputs(asset_root, scenario_directory, scenario)?
    else {
        return Ok((EconomyState::default(), Vec::new()));
    };
    ck_economy::starting_state_at_seed_with_fuel_climate(
        &rules,
        &data,
        &starts,
        ck_sim::Date {
            year: scenario.start.year,
            month: scenario.start.month,
            day: scenario.start.day,
            hour: scenario.start.hour,
        },
        seed,
        climate,
    )
    .map_err(|error| error.to_string())
}

/// Operation 0 for tests whose subject is the authored structural start (CK-588 E3).
#[cfg(test)]
pub(crate) fn starting_structural_economy(
    asset_root: &Path,
    scenario_directory: &Path,
    scenario: &Scenario,
    seed: u64,
) -> Result<(EconomyState, Vec<String>), String> {
    structural_economy_with_ways(asset_root, scenario_directory, scenario, seed, None)
}

/// The same start with the routes between its places, where there are any (CK-787).
#[cfg(test)]
pub(crate) fn structural_economy_with_ways(
    asset_root: &Path,
    scenario_directory: &Path,
    scenario: &Scenario,
    seed: u64,
    ways: Option<&mut dyn ck_economy::Ways>,
) -> Result<(EconomyState, Vec<String>), String> {
    let Some((rules, data, starts)) =
        starting_economy_inputs(asset_root, scenario_directory, scenario)?
    else {
        return Ok((EconomyState::default(), Vec::new()));
    };
    let start = ck_sim::Date {
        year: scenario.start.year,
        month: scenario.start.month,
        day: scenario.start.day,
        hour: scenario.start.hour,
    };
    let climate = if asset_root.join("game/weather.toml").exists() {
        super::setup::WeatherData::load(asset_root, scenario)?
            .normal_fuel_climate(start, rules.fuel_heat_base_tenths)?
    } else {
        std::collections::BTreeMap::new()
    };
    match ways {
        Some(ways) => ck_economy::build_structural_state_with_ways(
            &rules, &data, &starts, start, seed, &climate, ways,
        ),
        None => ck_economy::build_structural_state(&rules, &data, &starts, start, seed, &climate),
    }
    .map_err(|error| error.to_string())
}

/// Load the same authored rules, templates and land for either opening path.
pub(crate) fn starting_economy_inputs(
    asset_root: &Path,
    scenario_directory: &Path,
    scenario: &Scenario,
) -> Result<Option<(Rules, ScenarioEconomy, Vec<StartLocation>)>, String> {
    let rules_path = asset_root.join("game/economy.toml");
    if !rules_path.exists() {
        return Ok(None);
    }
    let rules = Rules::load(&rules_path).map_err(|error| error.to_string())?;
    let scenario_path = scenario_directory.join("economy.toml");
    let data = ScenarioEconomy::load(&scenario_path).map_err(|error| error.to_string())?;
    data.validate_cultures(&rules.peoples, &scenario_path.display().to_string())
        .map_err(|error| error.to_string())?;
    for location in &scenario.locations {
        if location.abandoned && data.places.contains_key(&location.id) {
            return Err(format!(
                "places.{}: abandoned location cannot have an economy entry",
                location.id
            ));
        }
    }
    for id in data.nobles.keys() {
        match scenario
            .locations
            .iter()
            .find(|location| location.id == *id)
        {
            None => return Err(format!("nobles.{id}: no such location")),
            Some(location) if location.abandoned => {
                return Err(format!(
                    "nobles.{id}: abandoned location cannot have a noble house"
                ));
            }
            Some(_) => {}
        }
    }
    let land = land_counts(scenario, &rules)?;
    let starts = scenario
        .locations
        .iter()
        .zip(land)
        .filter(|(location, _)| !location.abandoned)
        .map(|(location, land)| StartLocation {
            id: location.id.clone(),
            kind: scenario.location_kinds.kinds[location.kind_index]
                .id
                .clone(),
            size: location.size,
            latitude_e4: location.latitude_e4,
            land,
        })
        .collect::<Vec<_>>();
    Ok(Some((rules, data, starts)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use crate::game::tests::{shipped_economy_fixture, shipped_structural_fixture};

    #[test]
    fn map_water_counts_river_crossings_and_marine_islands() {
        let mut scenario = ck_map::fixture::location_scenario();
        scenario.locations.truncate(1);
        let crop = scenario.map.data.crop;
        let width = crop.width as usize;
        let index = |x: usize, y: usize| y * width + x;
        scenario.locations[0].cell = ck_map::Cell {
            x: crop.origin.x + 4,
            y: crop.origin.y + 4,
        };
        scenario.map.data.cells.fill(Surface::Lake);
        scenario.map.data.glacier.fill(false);
        scenario.catchment_owners.fill(None);
        scenario.catchment_owners[index(4, 4)] = Some(0);
        scenario.map.data.cells[index(4, 4)] = Surface::Land {
            terrain: 0,
            usable: true,
        };
        scenario.map.river_network = None;
        let terrain = vec!["pasture".to_owned(), "mountain".to_owned()];
        let lake_island = land_counts_on_foot(&scenario, &terrain).unwrap();
        assert!(!lake_island[0].marine_island);
        assert!(!lake_island[0].river);
        scenario.catchment_owners[index(4, 3)] = Some(0);
        let lake = land_counts_on_foot(&scenario, &terrain).unwrap();
        assert_eq!(lake[0].lake, 1);
        assert!(ck_economy::water_access(&lake[0], "river_fishing"));
        scenario.map.data.cells[index(4, 3)] = Surface::Sea { depth: 0 };
        let island = land_counts_on_foot(&scenario, &terrain).unwrap();
        assert!(island[0].marine_island);
        assert_eq!(island[0].shore, 1);
        assert!(ck_economy::water_access(&island[0], "seabird_fowling"));
        let mut network = ck_map::fixture::location_scenario()
            .map
            .river_network
            .unwrap();
        network.stretches.truncate(1);
        let point = |x: i32, y: i32| ck_map::FixedPoint {
            x: (crop.origin.x + x) * 32768 + 16384,
            y: (crop.origin.y + y) * 32768 + 16384,
        };
        network.stretches[0].points = vec![point(1, 4), point(7, 4)];
        scenario.map.river_network = Some(network);
        assert!(land_counts_on_foot(&scenario, &terrain).unwrap()[0].river);
        scenario.map.river_network.as_mut().unwrap().stretches[0].points =
            vec![point(1, 6), point(7, 6)];
        assert!(!land_counts_on_foot(&scenario, &terrain).unwrap()[0].river);

        scenario.map.river_network = None;
        scenario.map.data.crop.width = 25;
        scenario.map.data.crop.height = 20;
        scenario.map.data.cells = vec![
            Surface::Land {
                terrain: 0,
                usable: true
            };
            500
        ];
        scenario.map.data.cells[0] = Surface::Sea { depth: 0 };
        scenario.map.data.fertility = vec![1000; 500];
        scenario.map.data.glacier = vec![false; 500];
        scenario.catchment_owners = vec![Some(0); 500];
        let mainland = land_counts_on_foot(&scenario, &terrain).unwrap();
        assert_eq!(mainland[0].cliff, 0);
        assert!(!mainland[0].marine_island);
        assert!(!ck_economy::water_access(&mainland[0], "seabird_fowling"));
    }

    fn ireland_assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    /// Every place of `inland` starts with no level of a sea method.
    fn assert_no_sea_levels(rules: &Rules, state: &EconomyState, inland: &[String]) {
        for place in state
            .places
            .iter()
            .filter(|place| inland.contains(&place.id))
        {
            for building in &place.buildings {
                let kind = rules
                    .buildings
                    .iter()
                    .find(|item| item.id == building.kind)
                    .unwrap();
                for (method, levels) in kind.methods.iter().zip(&building.method_levels) {
                    assert!(
                        !["sea_fishing", "shore_gathering"].contains(&method.id.as_str())
                            || *levels == 0,
                        "{}: {} starts with {levels} levels of the sea method {}",
                        place.id,
                        building.kind,
                        method.id
                    );
                }
            }
        }
    }

    #[test]
    fn shipped_start_assigns_all_levels_and_some_fuel_methods() {
        let assets = ireland_assets();
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let (scenario, state, _) = shipped_structural_fixture();
        let mut fuel_levels = 0;
        let mut farm_fuel_levels = 0;
        let mut wood_places = 0;
        let mut turf_places = 0;
        let mut neither_places = 0;
        for place in &state.places {
            let farm = place
                .buildings
                .iter()
                .find(|building| building.kind == "farm");
            let wood = farm
                .and_then(|b| b.method_levels.get(2))
                .copied()
                .unwrap_or(0)
                > 0;
            let turf = farm
                .and_then(|b| b.method_levels.get(3))
                .copied()
                .unwrap_or(0)
                > 0;
            farm_fuel_levels += farm.map_or(0, |farm| farm.method_levels[2..].iter().sum::<u32>());
            wood_places += usize::from(wood);
            turf_places += usize::from(turf);
            neither_places += usize::from(!wood && !turf);
        }
        let counts = land_counts(&scenario, &rules).unwrap();
        let cannot_cut = counts
            .iter()
            .filter(|land| {
                land.land_cells.get("forest").copied().unwrap_or(0) < 4
                    && land.land_cells.get("bog").copied().unwrap_or(0) < 2
            })
            .count();
        eprintln!(
            "fuel start: wood={wood_places} turf={turf_places} neither_started={neither_places} cannot_cut={cannot_cut}"
        );
        let mut water_levels = 0;
        for place in &state.places {
            let location_index = scenario
                .locations
                .iter()
                .position(|location| location.id == place.id)
                .unwrap();
            for building in &place.buildings {
                if building.kind == "storehouse" {
                    continue;
                }
                let definition = rules
                    .buildings
                    .iter()
                    .find(|b| b.id == building.kind)
                    .unwrap();
                assert_eq!(
                    building.levels,
                    building.method_levels.iter().sum::<u32>(),
                    "{} {}",
                    place.id,
                    building.kind
                );
                for (method, count) in definition.methods.iter().zip(&building.method_levels) {
                    if *count > 0 {
                        assert!(
                            ck_economy::water_access(&counts[location_index], &method.id),
                            "{}: {}",
                            place.id,
                            method.id
                        );
                        if [
                            "sea_fishing",
                            "river_fishing",
                            "shore_gathering",
                            "seabird_fowling",
                        ]
                        .contains(&method.id.as_str())
                        {
                            water_levels += *count;
                        }
                    }
                    if ["forest", "bog"].contains(&method.resource.as_str()) {
                        fuel_levels += *count;
                    }
                }
            }
        }
        assert!(fuel_levels > 0);
        assert!(
            farm_fuel_levels > 0,
            "a farm's own fuel methods have levels"
        );
        assert!(water_levels > 0);
    }

    #[test]
    fn the_shipped_start_places_every_level_on_a_method_and_keeps_armaghs_demesne() {
        let assets = ireland_assets();
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let (_, state, report) = shipped_structural_fixture();
        for place in &state.places {
            for building in &place.buildings {
                let kind = rules
                    .buildings
                    .iter()
                    .find(|item| item.id == building.kind)
                    .unwrap();
                if kind.methods.is_empty() {
                    continue;
                }
                assert_eq!(
                    building.levels,
                    building.method_levels.iter().sum::<u32>(),
                    "{}: every level of {} is on a method",
                    place.id,
                    building.kind
                );
            }
        }
        assert!(
            report
                .iter()
                .all(|line| !line.starts_with("glendalough farm: cut levels")),
            "fuel methods now have room for Glendalough's farm levels: {report:?}"
        );
        let armagh = state
            .places
            .iter()
            .find(|place| place.id == "armagh")
            .unwrap();
        let demesne = armagh
            .buildings
            .iter()
            .find(|building| building.kind == "demesne")
            .expect("a shipped noble seat with a demesne");
        assert_eq!(demesne.levels, 1, "the demesne levels Armagh keeps today");
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The inland fixture keeps the structural gate, explicit fish deficit and first-noon orders together."
    )]
    fn shipped_places_with_no_sea_cell_open_no_sea_level_and_want_the_fish_they_lack() {
        let assets = ireland_assets();
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("the scenario loads");
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let land = land_counts(&scenario, &rules).unwrap();
        let (mut state, _) = crate::testing::shared_shipped_economy(0);
        let fish = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(index, good)| (good.category_supplied("fish", 1) > 0).then_some(index))
            .collect::<Vec<_>>();
        assert!(!fish.is_empty(), "the shipped fish class has members");
        let inland = scenario
            .locations
            .iter()
            .zip(&land)
            .filter(|(location, counts)| !location.abandoned && counts.sea == 0)
            .map(|(location, _)| location.id.clone())
            .collect::<Vec<_>>();
        assert!(
            !inland.is_empty(),
            "the shipped scenario has places with no sea cell"
        );
        assert_no_sea_levels(&rules, &state, &inland);
        // The market fixture needs a complete fish deficit before the first noon.
        for place in state
            .places
            .iter_mut()
            .filter(|place| inland.contains(&place.id))
        {
            for &good in &fish {
                ck_economy::fixtures::clear_fixture_good(place, good);
            }
        }
        // All shipped goods are known at the opening, so presence does not add a trial.
        let present = vec![true; rules.goods.len()];
        let mut deficits = BTreeMap::new();
        for place in state
            .places
            .iter()
            .filter(|place| inland.contains(&place.id))
        {
            let mut by_good = vec![0_u128; rules.goods.len()];
            for (index, pop) in place.pops.iter().enumerate() {
                let targets = ck_economy::live_food_targets_cultured(
                    &rules,
                    place,
                    index,
                    &state.culture_goods[&pop.culture],
                    &present,
                )
                .unwrap();
                for &good in &fish {
                    let account: u128 = place
                        .buildings
                        .iter()
                        .filter_map(|building| building.storehouse_accounts.as_ref())
                        .map(|accounts| u128::from(accounts.pops[index][good]))
                        .sum();
                    let holding = u128::from(pop.stock[good]) + account;
                    by_good[good] += targets[good].saturating_sub(holding);
                }
            }
            deficits.insert(place.id.clone(), by_good);
        }
        // The orders the first noon's price step cached, on the scenario's own start date.
        ck_economy::run_daily_economy(
            &rules,
            &mut state,
            ck_sim::Date {
                year: scenario.start.year,
                month: scenario.start.month,
                day: scenario.start.day,
                hour: 12,
            },
        )
        .unwrap();
        let mut places_buying_fish = 0;
        for place in state
            .places
            .iter()
            .filter(|place| inland.contains(&place.id))
        {
            let orders = place
                .last_market_orders
                .as_ref()
                .expect("the day's orders are kept");
            for &good in &fish {
                assert!(
                    orders.buy_units[good] <= deficits[&place.id][good],
                    "{}: {} ordered above the opening deficit",
                    place.id,
                    rules.goods[good].id,
                );
            }
            let short = fish.iter().any(|&index| deficits[&place.id][index] > 0);
            let buys = fish.iter().any(|&index| orders.buy_units[index] > 0);
            assert_eq!(
                buys, short,
                "{}: fish-class orders must match the opening deficit",
                place.id
            );
            places_buying_fish += usize::from(buys);
        }
        assert!(
            places_buying_fish > 0,
            "some inland place orders a member of the fish class"
        );
    }

    #[test]
    fn land_counts_fixture_assigns_boundary_cells_once_and_ignores_water_unowned_and_glacier() {
        let owners = [Some(0), Some(0), Some(0), None, Some(1), Some(1)];
        let cells = [
            Surface::Sea { depth: 2 },
            Surface::Lake,
            Surface::Land {
                terrain: 0,
                usable: false,
            },
            Surface::Land {
                terrain: 0,
                usable: true,
            },
            Surface::Land {
                terrain: 1,
                usable: true,
            },
            Surface::Land {
                terrain: 0,
                usable: true,
            },
        ];
        let fertility = [0, 0, 600, 900, 400, 0];
        let glacier = [false, false, false, false, false, true];
        let terrain = ["pasture".to_owned(), "forest".to_owned()];
        assert_eq!(
            land_counts_from_cells(&owners, &cells, &fertility, &glacier, &terrain, 2).unwrap(),
            [
                LandCounts {
                    land_cells: BTreeMap::from([("pasture".to_owned(), 1)]),
                    fertility_pm: BTreeMap::from([("pasture".to_owned(), 600)]),
                    fertile_cells: 1,
                    fertile_cells_by_terrain: BTreeMap::from([("pasture".to_owned(), 1)]),
                    sea: 1,
                    lake: 1,
                    ..Default::default()
                },
                LandCounts {
                    land_cells: BTreeMap::from([("forest".to_owned(), 1)]),
                    fertility_pm: BTreeMap::from([("forest".to_owned(), 400)]),
                    fertile_cells: 1,
                    fertile_cells_by_terrain: BTreeMap::from([("forest".to_owned(), 1)]),
                    sea: 0,
                    ..Default::default()
                },
            ]
        );
    }

    #[test]
    fn outside_ore_adapter_shares_the_map_and_excludes_owned_and_water_cells() {
        let directory = ireland_assets().join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).unwrap();
        let rules = Rules::load(ireland_assets().join("game/economy.toml")).unwrap();
        let counts = land_counts(&scenario, &rules).unwrap();
        let ore = &scenario.map.data.materials["iron_ore"];
        let first = counts
            .iter()
            .find_map(|count| count.ore_reach.as_ref())
            .unwrap();
        assert_eq!(first.grid.ore_pm, *ore);
        let shared = counts.iter().find_map(|count| count.commons.as_ref());
        let shared = shared.unwrap();
        assert_ne!(**shared, ck_economy::common_grazing::Commons::default());
        for (index, ((cell, owner), available)) in scenario
            .map
            .data
            .cells
            .iter()
            .zip(&scenario.catchment_owners)
            .zip(&first.grid.unowned_land)
            .enumerate()
        {
            assert_eq!(
                *available,
                owner.is_none() && matches!(cell, Surface::Land { .. }),
                "cell {index}"
            );
        }
        for (index, count) in counts.iter().enumerate() {
            if let Some(reach) = &count.ore_reach {
                assert_eq!(reach.place, index);
                assert!(std::sync::Arc::ptr_eq(&reach.grid, &first.grid));
                // The grass beyond the places is found once for all of them (CK-880).
                let commons = count.commons.as_ref().expect("a place on the map");
                assert!(std::sync::Arc::ptr_eq(commons, shared));
                let location = &scenario.locations[index];
                assert_eq!(
                    reach.site.row_scale,
                    ck_map::ground_scale_for_row(i64::from(location.cell.y))
                );
                assert_eq!(
                    i64::from(reach.site.x) + i64::from(scenario.map.data.crop.origin.x),
                    i64::from(location.cell.x)
                );
                assert_eq!(
                    i64::from(reach.site.y) + i64::from(scenario.map.data.crop.origin.y),
                    i64::from(location.cell.y)
                );
            }
        }
    }

    #[test]
    fn ireland_start_loads_and_land_counts_exclude_lakes_unusable_land_and_unowned_cells() {
        let assets = ireland_assets();
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).unwrap();
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let counts = land_counts(&scenario, &rules).unwrap();
        assert_eq!(counts.len(), scenario.locations.len());

        let mut expected = vec![LandCounts::default(); scenario.locations.len()];
        for (index, (owner, cell)) in scenario
            .catchment_owners
            .iter()
            .zip(&scenario.map.data.cells)
            .enumerate()
        {
            let Some(owner) = owner else {
                continue;
            };
            if scenario.map.data.glacier[index] {
                continue;
            }
            match cell {
                Surface::Sea { .. } => expected[*owner].sea += 1,
                Surface::Land { terrain, .. } => {
                    for (material, values) in &scenario.map.data.materials {
                        *expected[*owner]
                            .material_pm
                            .entry(material.clone())
                            .or_default() += u64::from(values[index]);
                    }
                    let name = &rules.terrain_order[usize::from(*terrain)];
                    *expected[*owner].land_cells.entry(name.clone()).or_default() += 1;
                    *expected[*owner]
                        .fertility_pm
                        .entry(name.clone())
                        .or_default() += u64::from(scenario.map.data.fertility[index]);
                    if scenario.map.data.fertility[index] > 0 {
                        expected[*owner].fertile_cells += 1;
                        *expected[*owner]
                            .fertile_cells_by_terrain
                            .entry(name.clone())
                            .or_default() += 1;
                    }
                }
                Surface::Lake => expected[*owner].lake += 1,
            }
        }
        add_water_access(&scenario, &rules.terrain_order, &mut expected).unwrap();
        for (actual, reference) in counts.iter().zip(&mut expected) {
            reference.ore_reach.clone_from(&actual.ore_reach);
            reference.commons.clone_from(&actual.commons);
        }
        assert_eq!(
            counts, expected,
            "owned glaciers and lakes are excluded from land and fertility"
        );
        assert!(counts.iter().any(|count| count.sea > 0));
        assert!(counts.iter().any(|count| !count.land_cells.is_empty()));

        let (state, report) =
            starting_structural_economy(&assets, &directory, &scenario, 0).unwrap();
        assert_eq!(state.places.len(), 123);
        assert!(
            report
                .iter()
                .any(|line| line.contains("starts over building cap"))
        );
        assert!(
            report
                .iter()
                .filter(|line| line.contains(" farm: cut units "))
                .all(|line| !line.ends_with("-> 0 (no method has enough land or sea)")),
            "no place loses every authored farm level: {report:?}"
        );
        for id in ["emly", "uisneach", "monasterboice", "lagore"] {
            assert!(
                state
                    .places
                    .iter()
                    .find(|place| place.id == id)
                    .unwrap()
                    .buildings
                    .iter()
                    .any(|building| building.kind == "farm" && building.levels > 0),
                "{id} keeps its authored farm levels"
            );
        }
        let mayo = state
            .places
            .iter()
            .find(|place| place.id == "mayo")
            .unwrap();
        assert!(
            mayo.pops
                .iter()
                .any(|pop| pop.kind == "clergy" && pop.culture == "northumbrian")
        );
    }

    /// The smallest household whose workers, at 400‰ dependents, number at least `workers`.
    fn household_heads(workers: u64) -> u64 {
        (workers..=workers * 2)
            .find(|heads| heads - heads * 400 / 1000 >= workers)
            .unwrap()
    }

    fn demesne_vacancies(report: &[String], id: &str, building: usize) -> u64 {
        let prefix = format!("{id}: building {building} (demesne) job ");
        report
            .iter()
            .filter_map(|line| {
                line.strip_prefix(&prefix)?
                    .split_once(": ")?
                    .1
                    .strip_suffix(" vacancies")?
                    .parse::<u64>()
                    .ok()
            })
            .sum()
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Each named noble house shares one opening witness"
    )]
    fn the_768_start_gives_each_of_the_34_noble_houses_a_demesne_and_its_labourers() {
        let assets = ireland_assets();
        let directory = assets.join("scenarios/ireland-768");
        let data = ScenarioEconomy::load(directory.join("economy.toml")).unwrap();
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let demesne_def = rules
            .buildings
            .iter()
            .find(|item| item.id == "demesne")
            .unwrap();
        let (scenario, state, report) = shipped_structural_fixture();
        // 33 houses of the P1 start and, from CK-370, Carraig Aille (one level).
        assert_eq!(data.nobles.len(), 34);

        let (mut heads_added, mut jobs_filled, mut nobles_total) = (0, 0, 0);
        for (id, noble) in &data.nobles {
            let place = state.places.iter().find(|place| place.id == *id).unwrap();
            // One noble pop of the given culture, religion and heads.
            let nobles = place
                .pops
                .iter()
                .filter(|pop| pop.kind == "noble")
                .collect::<Vec<_>>();
            assert_eq!(nobles.len(), 1, "{id}");
            assert_eq!(
                (nobles[0].culture.as_str(), nobles[0].religion.as_str()),
                (noble.culture.as_str(), noble.religion.as_str()),
                "{id}"
            );
            assert_eq!(
                nobles[0].workers + nobles[0].dependents,
                noble.people,
                "{id}"
            );
            nobles_total += noble.people;

            // The demesne at its authored levels, with the nobles as its owners.
            let demesne_index = place
                .buildings
                .iter()
                .position(|building| building.kind == "demesne")
                .unwrap();
            let demesne = &place.buildings[demesne_index];
            assert!(demesne.units <= noble.demesne_levels * 5, "{id}");
            let noble_index = place
                .pops
                .iter()
                .position(|pop| pop.kind == "noble")
                .unwrap();
            assert_eq!(
                demesne.employment[noble_index]
                    .jobs
                    .get("steward")
                    .copied()
                    .unwrap_or(0),
                u64::from(demesne.method_levels[0]),
                "{id}: one steward per crop level"
            );

            // The labourers: one pop of the place's culture and religion; the heads added and the jobs
            // filled are separate numbers.
            let place_culture = data.places[id].culture.as_deref().unwrap();
            let labourers = place
                .pops
                .iter()
                .enumerate()
                .filter(|(_, pop)| pop.kind == "labourer")
                .collect::<Vec<_>>();
            assert_eq!(
                labourers.len(),
                1,
                "{id}: the household joins the place's one labourer pop"
            );
            let (labourer_index, pop) = labourers[0];
            assert_eq!(pop.culture, place_culture, "{id}");
            let location = scenario
                .locations
                .iter()
                .find(|location| location.id == *id)
                .unwrap();
            let kind = &scenario.location_kinds.kinds[location.kind_index].id;
            let (defaults, override_) = data.resolve(kind, location.size, id).unwrap();
            let existing = override_.labourers.unwrap_or(defaults.labourers);
            let added = pop.workers + pop.dependents - existing;
            let jobs: u64 = demesne_def
                .methods
                .iter()
                .zip(&demesne.method_levels)
                .map(|(method, levels)| {
                    u64::from(*levels)
                        * method
                            .jobs
                            .iter()
                            .filter(|job| !job.manager)
                            .map(|job| u64::from(job.places))
                            .sum::<u64>()
                })
                .sum();
            // CK-704: the smallest household that leaves none of these places empty, so never fewer workers than places. A
            // monastery beside the seat is left out of that count and may take some of the workers.
            assert!(
                added >= household_heads(jobs),
                "{id}: {added} heads for {jobs} places"
            );
            heads_added += added;
            let vacancies = demesne_vacancies(&report, id, demesne_index);
            let religious = place
                .buildings
                .iter()
                .any(|building| ["monastery", "nunnery"].contains(&building.kind.as_str()));
            assert!(religious || vacancies == 0, "{id}: {vacancies} empty");
            assert_eq!(
                demesne.employment[labourer_index].workers + vacancies,
                jobs,
                "{id}: vacancies account for unfilled jobs"
            );
            jobs_filled += demesne.employment[labourer_index].workers;
        }
        assert_eq!(nobles_total, 1200);
        assert!(jobs_filled > 0 && heads_added >= jobs_filled);
    }

    #[test]
    fn dunseverick_has_a_dal_riatan_house_and_armagh_one_shared_labourer_pop() {
        let (_, state, _) = shipped_structural_fixture();
        // Dún Sobhairce's house is dal_riatan in an ulaid place, over ulaid labourers.
        let dunseverick = state
            .places
            .iter()
            .find(|place| place.id == "dunseverick")
            .unwrap();
        let culture_of = |kind: &str| {
            dunseverick
                .pops
                .iter()
                .find(|pop| pop.kind == kind)
                .unwrap()
                .culture
                .clone()
        };
        assert_eq!(
            (
                culture_of("noble").as_str(),
                culture_of("labourer").as_str()
            ),
            ("dal_riatan", "ulaid")
        );

        // Armagh's demesne labourers are the monastery's labourer pop, employed in both buildings.
        let armagh = state
            .places
            .iter()
            .find(|place| place.id == "armagh")
            .unwrap();
        let labourers = armagh
            .pops
            .iter()
            .enumerate()
            .filter(|(_, pop)| pop.kind == "labourer")
            .collect::<Vec<_>>();
        assert_eq!(labourers.len(), 1);
        let employment = &labourers[0].1.employment;
        for kind in ["monastery", "demesne"] {
            let index = armagh
                .buildings
                .iter()
                .position(|building| building.kind == kind)
                .unwrap();
            assert!(
                employment[index].workers > 0,
                "armagh labourers work in the {kind}"
            );
        }
    }

    #[test]
    fn a_noble_house_at_an_unknown_or_abandoned_place_is_refused() {
        let assets = ireland_assets();
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).unwrap();
        let original = std::fs::read_to_string(directory.join("economy.toml")).unwrap();
        for (id, expected) in [
            ("atlantis", "nobles.atlantis: no such location"),
            (
                "emain_macha",
                "nobles.emain_macha: abandoned location cannot have a noble house",
            ),
        ] {
            let temporary = std::env::temp_dir().join(format!("ck359-{id}-{}", std::process::id()));
            std::fs::create_dir_all(&temporary).unwrap();
            std::fs::write(
                temporary.join("economy.toml"),
                format!(
                    "{original}\n[nobles.{id}]\nculture=\"ulaid\"\nreligion=\"christianity\"\npeople=20\ndemesne_levels=1\n"
                ),
            )
            .unwrap();
            let error = starting_economy(&assets, &temporary, &scenario).unwrap_err();
            std::fs::remove_dir_all(&temporary).unwrap();
            assert_eq!(error, expected);
        }
    }

    #[test]
    fn ck536_scenario_load_refuses_unknown_abandoned_and_duplicate_stone_places() {
        let assets = ireland_assets();
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).unwrap();
        let original = std::fs::read_to_string(directory.join("economy.toml")).unwrap();
        let line = "stone_built = [\"illaunloughan\", \"skellig_michael\"]";
        assert!(original.contains(line));
        for (value, entry) in [
            ("[\"atlantis\"]", "stone_built.atlantis"),
            ("[\"emain_macha\"]", "stone_built.emain_macha"),
            (
                "[\"illaunloughan\", \"illaunloughan\"]",
                "stone_built.illaunloughan",
            ),
        ] {
            let temporary =
                std::env::temp_dir().join(format!("ck536-{entry}-{}", std::process::id()));
            std::fs::create_dir_all(&temporary).unwrap();
            std::fs::write(
                temporary.join("economy.toml"),
                original.replace(line, &format!("stone_built = {value}")),
            )
            .unwrap();
            let error = starting_economy(&assets, &temporary, &scenario).unwrap_err();
            std::fs::remove_dir_all(&temporary).unwrap();
            assert!(error.contains(entry), "{error}");
        }
    }

    #[test]
    fn r21_new_places_keep_the_designer_cultures_and_religions() {
        let path = ireland_assets().join("scenarios/ireland-768/economy.toml");
        let data = ScenarioEconomy::load(path).unwrap();
        let expected = [
            ("croaghan_hill", "northern_ui_neill"),
            ("gowran", "mumu"),
            ("mullaghmast", "laigin"),
            ("locha_lein", "mumu"),
            ("ui_maine_seat", "connachta"),
            ("tailtiu", "mide_brega"),
            ("tir_amalgaid", "connachta"),
            ("corco_modruad", "connachta"),
            ("ui_echach_seat", "cruthin"),
            ("aidne_seat", "connachta"),
            ("inchbofin", "mide_brega"),
            ("inchcleraun", "mide_brega"),
            ("rechru", "mide_brega"),
            ("inis_patraic", "mide_brega"),
            ("inishmacsaint", "airgialla"),
            ("inishkeel", "northern_ui_neill"),
            ("white_island", "airgialla"),
            ("hare_island", "mide_brega"),
            ("tethbae_seat", "mide_brega"),
            ("church_island_valentia", "mumu"),
            ("illaunloughan", "mumu"),
            ("inishkea_north", "connachta"),
            ("inishglora", "connachta"),
            ("church_island_currane", "mumu"),
            ("spike_island", "mumu"),
            ("cairpre_seat", "northern_ui_neill"),
            ("granard", "mide_brega"),
            ("loegaire_seat", "mide_brega"),
            ("uliathain_seat", "mumu"),
            ("ciarraige_seat", "mumu"),
            ("monaincha", "mumu"),
        ];
        assert_eq!(expected.len(), 31);
        for (id, culture) in expected {
            let place = &data.places[id];
            assert_eq!(place.culture.as_deref(), Some(culture), "{id}");
            assert_eq!(place.religion.as_deref(), Some("christianity"), "{id}");
            assert_eq!(
                place.clergy_religion.as_deref(),
                Some("christianity"),
                "{id}"
            );
        }
        assert!(!data.defaults.contains_key("royal_site"));
        assert!(!data.places.contains_key("dunamase") && !data.places.contains_key("cahercommaun"));
    }

    #[test]
    fn abandoned_sites_have_no_economy_and_explicit_entries_are_rejected() {
        let assets = ireland_assets();
        let directory = assets.join("scenarios/ireland-768");
        let (scenario, state, _) = shipped_structural_fixture();
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let counts = land_counts(&scenario, &rules).unwrap();
        for (index, place) in scenario
            .locations
            .iter()
            .enumerate()
            .filter(|(_, p)| p.abandoned)
        {
            assert!(!state.places.iter().any(|p| p.id == place.id));
            assert_eq!(counts[index], LandCounts::default());
        }
        assert_eq!(state.places.len(), 123);
        let temp = std::env::temp_dir().join(format!("ck358-abandoned-{}", std::process::id()));
        std::fs::create_dir_all(&temp).unwrap();
        let mut data = std::fs::read_to_string(directory.join("economy.toml")).unwrap();
        data.push_str("\n[places.emain_macha]\nculture = \"ulaid\"\nreligion = \"christianity\"\n");
        std::fs::write(temp.join("economy.toml"), data).unwrap();
        let error = starting_economy(&assets, &temp, &scenario).unwrap_err();
        std::fs::remove_dir_all(temp).unwrap();
        assert!(
            error.contains("emain_macha") && error.contains("abandoned"),
            "{error}"
        );
    }

    const fn september_payday_noon(month: u8, day: u8) -> ck_sim::Date {
        ck_sim::Date {
            year: 768,
            month,
            day,
            hour: 12,
        }
    }

    /// Both witnesses play the same two August days before running closing payday.
    fn before_september_payday() -> &'static (Rules, EconomyState) {
        static BEFORE: std::sync::LazyLock<(Rules, EconomyState)> =
            std::sync::LazyLock::new(|| {
                let assets = ireland_assets();
                let directory = assets.join("scenarios/ireland-768");
                let mut scenario = ck_map::load_scenario(&directory).unwrap();
                scenario.start.month = 8;
                scenario.start.day = 30;
                let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
                let (mut state, _) = starting_economy(&assets, &directory, &scenario).unwrap();
                for day in [30, 31] {
                    ck_economy::run_daily_economy(
                        &rules,
                        &mut state,
                        september_payday_noon(8, day),
                    )
                    .unwrap();
                }
                (rules, state)
            });
        &BEFORE
    }

    #[test]
    fn ck517_shipped_september_payday_food_journal_is_bounded_by_production_and_losses() {
        let (rules, before_payday) = before_september_payday();
        let mut state = before_payday.clone();
        let before = state
            .places
            .iter()
            .flat_map(|place| place.pops.iter())
            .map(|pop| {
                let incoming = &pop.consumption.food_history;
                let outgoing = &pop.consumption.food_out_history;
                (
                    incoming.expected_kcal(),
                    incoming.forecast_months()[1],
                    outgoing.expected_kcal(),
                    outgoing.forecast_months()[1],
                )
            })
            .collect::<Vec<_>>();
        // Exercise the live closing payday separately so the journal can be inspected before the noon draws.
        let ledger =
            ck_economy::run_closing_payday(rules, &mut state, september_payday_noon(9, 1)).unwrap();
        let mut incoming = 0_u128;
        let mut outgoing = 0_u128;
        for (pop, (old_in, expired_in, old_out, expired_out)) in state
            .places
            .iter()
            .flat_map(|place| place.pops.iter())
            .zip(before)
        {
            incoming +=
                pop.consumption.food_history.expected_kcal() + u128::from(expired_in) - old_in;
            outgoing += pop.consumption.food_out_history.expected_kcal() + u128::from(expired_out)
                - old_out;
        }
        let produced: u128 = ledger
            .produced
            .iter()
            .zip(&rules.goods)
            .map(|(units, good)| u128::from(*units) * u128::from(good.kcal))
            .sum();
        let lost: u128 = ledger
            .lost
            .iter()
            .zip(&rules.goods)
            .map(|(units, good)| u128::from(*units) * u128::from(good.kcal))
            .sum();
        assert!(
            incoming > 0 && outgoing > 0,
            "payday must transfer food: {incoming}, {outgoing}"
        );
        assert!(
            incoming <= outgoing + produced,
            "net receipts cannot exceed gross food output"
        );
        assert!(
            outgoing <= incoming + lost,
            "unmatched payments cannot exceed all food lost to capacity"
        );
        ck_economy::run_daily_economy(rules, &mut state, september_payday_noon(9, 2)).unwrap();
    }

    #[test]
    fn starting_wage_handoff_uses_the_authored_scenario_month() {
        let assets = ireland_assets();
        let directory = assets.join("scenarios/ireland-768");
        let (scenario, october_state, _) = shipped_economy_fixture();
        assert_eq!(
            scenario.start.month, 10,
            "the shipped fixture starts in October"
        );
        let mut june_scenario = scenario.clone();
        june_scenario.start.month = 6;
        let (june_state, _) = starting_economy(&assets, &directory, &june_scenario).unwrap();

        let october_offers: Vec<_> = october_state
            .places
            .iter()
            .flat_map(|place| place.buildings.iter().map(|building| &building.wage_offers))
            .collect();
        let june_offers: Vec<_> = june_state
            .places
            .iter()
            .flat_map(|place| place.buildings.iter().map(|building| &building.wage_offers))
            .collect();
        assert!(october_offers.iter().any(|offers| !offers.is_empty()));
        assert_ne!(
            october_offers, june_offers,
            "the initial offers use the scenario month"
        );
    }
}
