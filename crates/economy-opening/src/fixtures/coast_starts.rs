//! Starts of places by free ground and by the sea.

use crate::{StartLocation, build_structural_state, build_structural_state_with_ways};
use ck_economy::fixtures::nobles::{pasture, start_data};
use ck_economy::ore_claims::free_ground::{CutGround, CutMap};
use ck_economy::ore_claims::{OreGrid, OreHolders, OreReach, OreSite};
use ck_economy::{
    BuildingState, EconomyState, LandCounts, PlaceState, Rules, ScenarioEconomy, StartOverride,
};
use ck_economy_trade::Ways;
use ck_sim::Date;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The same rules where every head of a peasant pop is an adult, so that a place has people for all its levels (CK-815).
pub fn all_adults(mut rules: Rules) -> Rules {
    for kind in &mut rules.pop_types {
        kind.dependent_pm = 0;
    }
    rules
}

/// A map of one metre a cell with a place at its corner, and so many free cells of a kind at each distance.
pub fn around(free: &[(u32, CutGround, u32)]) -> OreReach {
    const COLUMNS: u32 = 3_010;
    let rows = free.iter().map(|(_, _, cells)| cells).sum::<u32>().max(1);
    let mut ground = vec![None; (COLUMNS * rows) as usize];
    let mut row = 0;
    for &(metres, kind, cells) in free {
        // A cell is 0.99857 metres wide here, so the next column lies just past the metre.
        let column = (u64::from(metres) * 65_536).div_ceil(839 * 78);
        for _ in 0..cells {
            ground[usize::try_from(u64::from(row * COLUMNS) + column).unwrap()] = Some(kind);
            row += 1;
        }
    }
    let count = ground.len();
    let mut unowned_land = vec![true; count];
    unowned_land[0] = false;
    OreReach {
        grid: Arc::new(OreGrid {
            width: COLUMNS,
            height: rows,
            ore_pm: vec![0; count],
            unowned_land,
            cut: CutMap {
                ground,
                pieces: vec![1; count],
            },
        }),
        site: OreSite {
            x: 0,
            y: 0,
            row_scale: 78,
            catchment_metres: 0,
        },
        piece: Some(1),
        across: None,
        place: 0,
        holders: Arc::new(OreHolders::default()),
    }
}

/// Pasture for fields and herds, own forest and bog, and free ground beyond.
pub fn land(own_forest: u32, own_bog: u32, free: &[(u32, CutGround, u32)]) -> LandCounts {
    let mut land = pasture(400, 1000);
    land.land_cells.insert("forest".into(), own_forest);
    land.land_cells.insert("bog".into(), own_bog);
    land.ore_reach = Some(around(free));
    land
}

pub fn people(peasants: u64, clergy: u64, labourers: u64) -> StartOverride {
    StartOverride {
        culture: Some("ulaid".to_owned()),
        religion: Some("christianity".to_owned()),
        clergy_religion: Some("christianity".to_owned()),
        peasants: Some(peasants),
        clergy: Some(clergy),
        labourers: Some(labourers),
        ..StartOverride::default()
    }
}

/// The start of these places, in this order, each with a farm of so many levels.
pub fn begin(
    rules: &Rules,
    farm_levels: u32,
    places: &[(&str, StartOverride, &LandCounts)],
) -> (EconomyState, Vec<String>) {
    begin_with(rules, start_data(None, 0, 0, farm_levels), places, None)
}

/// The start of these places from `data`, with the routes between them where they are given.
pub fn begin_with(
    rules: &Rules,
    mut data: ScenarioEconomy,
    places: &[(&str, StartOverride, &LandCounts)],
    ways: Option<&mut dyn Ways>,
) -> (EconomyState, Vec<String>) {
    data.places = places
        .iter()
        .map(|(id, people, _)| ((*id).to_owned(), people.clone()))
        .collect();
    let locations = places
        .iter()
        .map(|(id, _, land)| StartLocation {
            id: (*id).to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: (*land).clone(),
        })
        .collect::<Vec<_>>();
    let first = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 0,
    };
    let climate = BTreeMap::new();
    match ways {
        Some(ways) => {
            build_structural_state_with_ways(rules, &data, &locations, first, 0, &climate, ways)
        }
        None => build_structural_state(rules, &data, &locations, first, 0, &climate),
    }
    .unwrap()
}

pub const SALT: &str = "salt_boiling";

/// So many levels of a method at a place.
pub fn count(rules: &Rules, place: &PlaceState, method: &str) -> usize {
    let of = |building: &BuildingState| {
        let kind = rules.buildings.iter().find(|kind| kind.id == building.kind);
        let records = building.level_records.iter();
        records
            .filter(|record| kind.unwrap().methods[record.method as usize].id == method)
            .count()
    };
    place.buildings.iter().map(of).sum()
}

/// A place by the sea without forest of its own, on this free ground.
pub fn shore(own_bog: u32, free: &[(u32, CutGround, u32)]) -> LandCounts {
    LandCounts {
        sea: 1,
        ..land(0, own_bog, free)
    }
}
