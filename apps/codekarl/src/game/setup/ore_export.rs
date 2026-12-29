//! Exporting claimed ore, forest and bog ground as a debug PNG.

use std::{collections::BTreeMap, path::Path};

use ck_economy::ore_claims::{MINIMUM_ORE_PM, free_ground::CutGround};

use super::Prepared;

impl Prepared {
    /// Export the loaded, validated world without advancing it.
    pub(crate) fn export_ore_claims(&self, path: &Path) -> Result<(), String> {
        let scenario = &self.scenario;
        let map = &scenario.map.data;
        let (digging, held) = claimed_ground(&self.simulation.state().economy)?;
        let grounds = match self.economy_rules.as_deref() {
            Some(rules) => {
                crate::game::free_ground::cut_map(scenario, &rules.terrain_order)?.ground
            }
            None => Vec::new(),
        };
        let pixels = ore_claim_pixels(scenario, &grounds, &digging, &held)?;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(file, map.crop.width, map.crop.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&pixels).map_err(|e| e.to_string())
    }
}

/// The places that dig ore of their own land, and the holder of each cell held beyond places' land, for ore, wood and turf.
type ClaimedGround<'a> = (
    std::collections::BTreeSet<&'a str>,
    BTreeMap<usize, &'a str>,
);

fn claimed_ground(economy: &ck_economy::EconomyState) -> Result<ClaimedGround<'_>, String> {
    let mut digging = std::collections::BTreeSet::new();
    let mut held = BTreeMap::new();
    for place in &economy.places {
        for record in place
            .buildings
            .iter()
            .flat_map(|building| &building.level_records)
        {
            let Some(claim) = &record.ore_claim else {
                continue;
            };
            // A level that cuts wood or turf names its ground; its own cells are no ore.
            if claim.local_pm > 0 && record.ground.is_none() {
                digging.insert(place.id.as_str());
            }
            for &cell in &claim.cells {
                held.insert(
                    usize::try_from(cell).map_err(|e| e.to_string())?,
                    place.id.as_str(),
                );
            }
        }
    }
    Ok((digging, held))
}

fn ore_place_colour(id: &str) -> [u8; 3] {
    let hash = id.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    [
        96 + u8::try_from(hash & 127).unwrap_or_default(),
        96 + u8::try_from((hash >> 8) & 127).unwrap_or_default(),
        96 + u8::try_from((hash >> 16) & 127).unwrap_or_default(),
    ]
}

/// The ore of the map in grey, the forest and bog beyond places' land without such ore in two plain shades, places' own
/// land tinted, and the held cells of all three in their holders' colours.
fn ore_claim_pixels(
    scenario: &ck_map::Scenario,
    grounds: &[Option<CutGround>],
    digging: &std::collections::BTreeSet<&str>,
    held: &BTreeMap<usize, &str>,
) -> Result<Vec<u8>, String> {
    let map = &scenario.map.data;
    let ore = map
        .materials
        .get("iron_ore")
        .ok_or("map has no iron ore layer")?;
    let width = usize::try_from(map.crop.width).map_err(|e| e.to_string())?;
    let mut pixels = vec![0_u8; map.cells.len() * 3];
    for (index, surface) in map.cells.iter().enumerate() {
        if !matches!(surface, ck_map::Surface::Land { .. }) {
            continue;
        }
        let gray = u8::try_from(u32::from(ore[index]).min(1000) * 255 / 1000).unwrap_or(u8::MAX);
        let mut rgb = match grounds.get(index).copied().flatten() {
            Some(CutGround::Forest) if ore[index] < MINIMUM_ORE_PM => [0, 72, 0],
            Some(CutGround::Bog) if ore[index] < MINIMUM_ORE_PM => [72, 44, 0],
            _ => [gray; 3],
        };
        if let Some(owner) = scenario.catchment_owners[index] {
            let id = scenario.locations[owner].id.as_str();
            rgb = if digging.contains(id) {
                [gray / 2, gray, gray / 2]
            } else {
                [gray / 2, gray / 2, gray]
            };
        }
        if let Some(id) = held.get(&index) {
            rgb = ore_place_colour(id);
        }
        pixels[index * 3..index * 3 + 3].copy_from_slice(&rgb);
    }
    for location in &scenario.locations {
        if !held.values().any(|id| *id == location.id) {
            continue;
        }
        let x = i64::from(location.cell.x) - i64::from(map.crop.origin.x);
        let y = i64::from(location.cell.y) - i64::from(map.crop.origin.y);
        if x >= 0 && y >= 0 && x < i64::from(map.crop.width) && y < i64::from(map.crop.height) {
            let row = usize::try_from(y).map_err(|e| e.to_string())?;
            let column = usize::try_from(x).map_err(|e| e.to_string())?;
            let index = (row * width + column) * 3;
            pixels[index..index + 3].copy_from_slice(&[255, 255, 255]);
        }
    }
    Ok(pixels)
}

#[cfg(test)]
#[test]
fn ore_picture_colours_held_cells_and_marks_the_holder() {
    let mut scenario = ck_map::fixture::location_scenario();
    let map = &mut scenario.map.data;
    map.materials
        .insert("iron_ore".into(), vec![600; map.cells.len()]);
    let width = usize::try_from(map.crop.width).unwrap();
    let location = &scenario.locations[0];
    let marker = usize::try_from(location.cell.y - map.crop.origin.y).unwrap() * width
        + usize::try_from(location.cell.x - map.crop.origin.x).unwrap();
    let cells: Vec<_> = map
        .cells
        .iter()
        .enumerate()
        .filter_map(|(index, cell)| {
            (matches!(cell, ck_map::Surface::Land { .. }) && index != marker).then_some(index)
        })
        .take(2)
        .collect();
    let water = map
        .cells
        .iter()
        .position(|cell| !matches!(cell, ck_map::Surface::Land { .. }))
        .unwrap();
    scenario.catchment_owners[cells[0]] = Some(0);
    let id = scenario.locations[0].id.as_str();
    let digging = std::collections::BTreeSet::from([id]);
    let held = BTreeMap::from([(cells[1], id)]);
    let pixels = ore_claim_pixels(&scenario, &[], &digging, &held).unwrap();
    let pixel = |index: usize| &pixels[index * 3..index * 3 + 3];
    assert_eq!(pixel(water), &[0, 0, 0]);
    assert_eq!(pixel(cells[0]), &[76, 153, 76]);
    assert_ne!(pixel(cells[1]), &[153, 153, 153]);
    assert_ne!(pixel(cells[1]), &[0, 0, 0]);
    assert_eq!(pixel(marker), &[255, 255, 255]);
}

#[cfg(test)]
#[test]
fn the_picture_shades_free_forest_and_bog_and_colours_the_cells_cut_there() {
    let mut scenario = ck_map::fixture::location_scenario();
    let map = &mut scenario.map.data;
    let land: Vec<_> = (0..map.cells.len())
        .filter(|&index| matches!(map.cells[index], ck_map::Surface::Land { .. }))
        .collect();
    let [forest, bog, ore, cut, own] = land[..5] else {
        panic!("the fixture map has five cells of land");
    };
    let mut amounts = vec![0; map.cells.len()];
    amounts[ore] = 600;
    map.materials.insert("iron_ore".into(), amounts);
    scenario.catchment_owners.fill(None);
    scenario.catchment_owners[own] = Some(0);
    let mut grounds = vec![None; scenario.map.data.cells.len()];
    for index in [forest, ore, cut, own] {
        grounds[index] = Some(CutGround::Forest);
    }
    grounds[bog] = Some(CutGround::Bog);

    let rules = ck_economy::fixtures::shipped();
    let mut place = ck_economy::fixtures::place(&rules, 1);
    // The marker of the holder's own cell is drawn above the picture, so the holder is no place of the map.
    place.id = "holder".into();
    ck_economy::fixtures::fishery(&rules, &mut place);
    let mut economy = ck_economy::fixtures::world(vec![place]);
    let building = &mut economy.places[0].buildings[0];
    building.level_records = vec![ck_economy::LevelRecord {
        ore_claim: Some(ck_economy::ore_claims::SavedOreClaim {
            local_pm: 1000,
            cells: vec![u32::try_from(cut).unwrap()],
        }),
        ore_factor_pm: 900,
        weight_pm: 900,
        boat: None,
        boat_wear: ck_economy::boat_wear::BoatWear::default(),
        paused: false,
        number: 0,
        method: 0,
        ground: Some("bog".into()),
        paydays: 13,
        paydays_at_pause: None,
        paused_month: None,
        unpaid_work: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        shear_month: ck_economy::upkeep::ShearMonth::default(),
        upkeep_year: BTreeMap::new(),
        last_switch: None,
        byproduct_carries: BTreeMap::new(),
    }]
    .into();
    let (digging, held) = claimed_ground(&economy).unwrap();
    assert!(digging.is_empty(), "own bog cells are no ore");
    let pixels = ore_claim_pixels(&scenario, &grounds, &digging, &held).unwrap();
    let pixel = |index: usize| &pixels[index * 3..index * 3 + 3];
    assert_eq!(pixel(forest), &[0, 72, 0]);
    assert_eq!(pixel(bog), &[72, 44, 0]);
    assert_eq!(pixel(ore), &[153, 153, 153], "ore stays in sight");
    assert_eq!(pixel(cut), &ore_place_colour("holder"));
    assert_eq!(pixel(own), &[0, 0, 0], "own land keeps the tint of its ore");
}
