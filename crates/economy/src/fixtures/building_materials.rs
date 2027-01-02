//! Places and rules that the tests of more than one crate share (from `building_materials_tests.rs`).

use crate::Rules;
use crate::fixtures::flatten_pasture;
use std::path::Path;

pub fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    rules
}

pub fn good_at(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}
