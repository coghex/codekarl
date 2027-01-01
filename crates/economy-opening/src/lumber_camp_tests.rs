//! CK-498: the lumber camp, woodcutting moved out of the farms.
//!
//! A camp is a building of its own with one method, `woodcutting`, whose fellers are hired by the ordinary hiring and whose owners are
//! the place's pops of the owner type it was placed with. The opening places camps first.

use std::path::Path;

use super::noble_tests::start;
use super::*;
use crate::fixtures::nobles::{pasture, start_data};
use crate::fixtures::*;

fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    rules
}

fn camp_row(levels: u32, owner_type: &str) -> CampStart {
    CampStart {
        levels,
        owner_type: owner_type.to_owned(),
    }
}

fn forest(cells: u32) -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("forest".to_owned(), cells)]),
        ..LandCounts::default()
    }
}

/// Places `levels` of one camp on `land` at a fixture place, with the given budget.
fn place(
    rules: &Rules,
    land: &mut LandCounts,
    levels: u32,
    demand: &mut StartDemand,
    budget: Option<&mut land_claims::LandBudget>,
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

mod camp_opening;
