//! CK-495: straw, brushwood and hewn timber, and the wright's workshop that hews them.
//!
//! Straw is a by-product of the grain harvest at one and a half times the grain's weight, from the exact yield; brushwood is a fixed
//! by-product of land work in the hardwood season; hewn timber is made by wrights from hardwood.

use std::path::Path;

use super::tests::{flatten_pasture, shipped_production_fixture};
use super::*;

fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    rules
}

fn good_at(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

mod wood_fuels;
mod workshops;
