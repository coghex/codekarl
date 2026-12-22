//! CK-495: straw, brushwood and hewn timber, and the wright's workshop that hews them.
//!
//! Straw is a by-product of the grain harvest at one and a half times the grain's weight, from the exact yield; brushwood is a fixed
//! by-product of land work in the hardwood season; hewn timber is made by wrights from hardwood.

use std::path::Path;

use super::tests::{
    farm_with, flatten_pasture, level, set_monastery_staffing, shipped_production_fixture,
    stock_fixture_upkeep, sync_levels, two_method_staffing_fixture,
};
use super::*;

/// The shipped production fixture with every building's upkeep stocked, so that no level is short of its tools (CK-454).
fn production_fixture(rules: &Rules) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    for building in &mut state.places[0].buildings {
        stock_fixture_upkeep(rules, building);
    }
    state
}

fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    rules
}

fn at(month: u8) -> Date {
    Date {
        year: 768,
        month,
        day: 1,
        hour: 12,
    }
}

fn good_at(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

mod harvest;
mod wood_fuels;
mod workshops;
