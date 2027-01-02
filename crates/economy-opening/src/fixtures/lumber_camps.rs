//! Lumber camps of the start, and the forest that they stand on.

use crate::opening_buildings::place_camp;
use crate::opening_free_ground::FreeGround;
use crate::start_levels::StartDemand;
use ck_economy::fixtures::flatten_pasture;
use ck_economy::internal::opening::land_claims::LandBudget;
use ck_economy::{CampStart, DataError, FarmlandQuality, LandCounts, Rules};
use ck_economy_consumption::internal::opening::BuildingAssignment;
use std::collections::BTreeMap;
use std::path::Path;

pub fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    rules
}

pub fn camp_row(levels: u32, owner_type: &str) -> CampStart {
    CampStart {
        levels,
        owner_type: owner_type.to_owned(),
    }
}

pub fn forest(cells: u32) -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("forest".to_owned(), cells)]),
        ..LandCounts::default()
    }
}

/// Places `levels` of one camp on `land` at a fixture place, with the given budget.
pub fn place(
    rules: &Rules,
    land: &mut LandCounts,
    levels: u32,
    demand: &mut StartDemand,
    budget: Option<&mut LandBudget>,
) -> Result<BuildingAssignment, DataError> {
    place_camp(
        rules,
        "fort",
        0,
        &camp_row(levels, "peasant"),
        land,
        &mut 0,
        demand,
        &FarmlandQuality::uniform(1000),
        budget,
        &mut FreeGround::default(),
        (768, 10),
    )
}
