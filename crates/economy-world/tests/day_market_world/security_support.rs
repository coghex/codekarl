//! Shared security rules; the contract and population fixtures are with the crate's fixtures.

use std::path::Path;

use super::*;

pub(super) use ck_economy_world::fixtures::security_world::{
    basic_world, clientship_kind, date, make_contract, set_pop_people, status_sample,
};

pub(super) fn shipped_rules() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .expect("shipped economy rules load")
}
