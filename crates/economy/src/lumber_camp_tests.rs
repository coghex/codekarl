//! CK-498: the lumber camp, woodcutting moved out of the farms.
//!
//! A camp is a building of its own with one method, `woodcutting`, whose fellers are hired by the ordinary hiring and whose owners are
//! the place's pops of the owner type it was placed with. The opening places camps first.

use std::path::Path;

use super::*;

fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    tests::flatten_pasture(&mut rules);
    rules
}

mod tool_inputs;
